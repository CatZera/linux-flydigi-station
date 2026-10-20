//! 生命周期接缝(工单 07):事件脚本驱动的会话状态机测试。
//!
//! 假 hidraw(读脚本:静默/输入帧/EOF/读错误)+ 假 uhid 驱动共享一条
//! 时间线,把"会话结束 = 先写停震帧、后销毁虚拟设备"的顺序、静默窗口
//! 容忍、拔线恢复都钉在接缝上。真实睡眠唤醒/拔插/开关机循环属
//! 实机验收(docs/verified.md),这里覆盖等价的事件序列。

use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::sync::{Arc, Mutex};

use apex4d::hid::HidDevice;
use apex4d::lifecycle::Session;
use apex4d::uhid::{UhidBackend, UhidDevice, UhidEvent, VirtualDeviceParams};

// ---------------------------------------------------------------------------
// 假件:vendor 句柄(读脚本 + 写记录)与 uhid 后端,共享一条时间线
// ---------------------------------------------------------------------------

/// 所有可观测动作的先后记录(跨假件排序是这些测试的核心断言)。
type Timeline = Arc<Mutex<Vec<String>>>;

fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// 停止帧的独立字面值(12 字节零填充 `05 0F 00 00`)。
const STOP_FRAME: &str = "05 0f 00 00 00 00 00 00 00 00 00 00";

/// 读脚本的一步。
enum ReadStep {
    /// 一份 vendor 报文。
    Bytes(Vec<u8>),
    /// 内核侧关闭(Ok(0))。
    Eof,
    /// 读错误(拔线的 ENODEV 等)。
    Err(io::Error),
}

/// 假 vendor 通道:read 按脚本弹步(脚本空 = WouldBlock 静默),
/// write 全部记录进时间线。
struct ScriptedVendor {
    reads: Arc<Mutex<VecDeque<ReadStep>>>,
    timeline: Timeline,
}

impl ScriptedVendor {
    /// 测试中途追加读步(如静默窗口后开始推流)。
    fn push_read(&self, step: ReadStep) {
        self.reads.lock().unwrap().push_back(step);
    }
}

impl Read for ScriptedVendor {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self.reads.lock().unwrap().pop_front() {
            // 脚本耗尽 = 空闲流:非阻塞句柄的常态(静默窗口也在内)
            None => Err(io::Error::new(io::ErrorKind::WouldBlock, "无数据")),
            Some(ReadStep::Bytes(bytes)) => {
                buf[..bytes.len()].copy_from_slice(&bytes);
                Ok(bytes.len())
            }
            Some(ReadStep::Eof) => Ok(0),
            Some(ReadStep::Err(err)) => Err(err),
        }
    }
}

impl Write for ScriptedVendor {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.timeline
            .lock()
            .unwrap()
            .push(format!("vendor:write {}", hex(buf)));
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// 假 uhid 设备:create/input/destroy 都进时间线;内核事件从共享队列读。
struct TimelineDevice {
    timeline: Timeline,
    kernel_events: Arc<Mutex<VecDeque<UhidEvent>>>,
}

impl UhidDevice for TimelineDevice {
    fn send_input(&mut self, _report: &[u8]) -> io::Result<()> {
        self.timeline.lock().unwrap().push("uhid:input".into());
        Ok(())
    }
    fn read_event(&mut self) -> io::Result<Option<UhidEvent>> {
        Ok(self.kernel_events.lock().unwrap().pop_front())
    }
    fn get_report_reply(&mut self, _id: u32, _err: u16, _data: &[u8]) -> io::Result<()> {
        self.timeline
            .lock()
            .unwrap()
            .push("uhid:get_report_reply".into());
        Ok(())
    }
    fn set_report_reply(&mut self, _id: u32, _err: u16) -> io::Result<()> {
        self.timeline
            .lock()
            .unwrap()
            .push("uhid:set_report_reply".into());
        Ok(())
    }
    fn destroy(&mut self) -> io::Result<()> {
        self.timeline.lock().unwrap().push("uhid:destroy".into());
        Ok(())
    }
}

#[derive(Clone)]
struct TimelineBackend {
    timeline: Timeline,
    kernel_events: Arc<Mutex<VecDeque<UhidEvent>>>,
}

impl UhidBackend for TimelineBackend {
    fn create(&self, _params: &VirtualDeviceParams) -> io::Result<Box<dyn UhidDevice>> {
        self.timeline.lock().unwrap().push("uhid:create".into());
        Ok(Box::new(TimelineDevice {
            timeline: Arc::clone(&self.timeline),
            kernel_events: Arc::clone(&self.kernel_events),
        }))
    }
}

/// 一个测试世界的全部假件。
struct World {
    timeline: Timeline,
    reads: Arc<Mutex<VecDeque<ReadStep>>>,
    kernel_events: Arc<Mutex<VecDeque<UhidEvent>>>,
    backend: TimelineBackend,
}

impl World {
    fn new() -> Self {
        let timeline: Timeline = Arc::new(Mutex::new(Vec::new()));
        let reads = Arc::new(Mutex::new(VecDeque::new()));
        let kernel_events = Arc::new(Mutex::new(VecDeque::new()));
        Self {
            timeline: Arc::clone(&timeline),
            backend: TimelineBackend {
                timeline: Arc::clone(&timeline),
                kernel_events: Arc::clone(&kernel_events),
            },
            reads,
            kernel_events,
        }
    }

    /// 当前的 vendor 句柄假件(与 supervisor 将来打开的同一脚本)。
    fn vendor(&self) -> ScriptedVendor {
        ScriptedVendor {
            reads: Arc::clone(&self.reads),
            timeline: Arc::clone(&self.timeline),
        }
    }

    fn push_read(&self, step: ReadStep) {
        self.reads.lock().unwrap().push_back(step);
    }

    fn timeline(&self) -> Vec<String> {
        self.timeline.lock().unwrap().clone()
    }
}

/// 一份普通 vendor 输入帧(与协议侧金样本同一布局,最小可解码)。
fn input_frame() -> Vec<u8> {
    let mut f = [0u8; 32];
    f[0] = 0x04;
    f[17] = 0x40; // 右摇杆 X
    f[19] = 0xC0; // 右摇杆 Y
    f[21] = 0x7F; // 左摇杆 X(中心)
    f[22] = 0x60; // 左摇杆 Y
    f.to_vec()
}

/// 上电窗口的命令应答帧(byte 15 命令回显)。
fn command_reply_frame() -> Vec<u8> {
    let mut f = [0u8; 32];
    f[0] = 0x04;
    f[15] = 0xEC; // GET_DEVICE_INFO 回显
    f.to_vec()
}

/// 合成一份 USB 形态 DS 输出报文(游戏 rumble)。
fn ds_output(flag0: u8, motor_right: u8, motor_left: u8) -> Vec<u8> {
    let mut report = vec![0u8; 48];
    report[0] = 0x02;
    report[1] = flag0;
    report[3] = motor_right;
    report[4] = motor_left;
    report
}

// ---------------------------------------------------------------------------
// 会话:上电静默窗口不误判离线、不重复建虚拟设备
// ---------------------------------------------------------------------------

#[test]
fn session_tolerates_a_silent_power_on_window_then_streams() {
    let world = World::new();
    let mut session = Session::start(&world.backend).unwrap();
    let mut vendor = world.vendor();

    // 上电初期:只有命令应答,然后是持续静默(脚本耗尽 = WouldBlock)。
    // 连推 500 拍(相当于秒级窗口):会话必须活着,不重建、不销毁
    world.push_read(ReadStep::Bytes(command_reply_frame()));
    for _ in 0..500 {
        assert!(
            session.tick(&mut vendor).unwrap(),
            "静默窗口的每一拍都会话继续"
        );
    }
    assert!(!session.is_finished());
    assert_eq!(
        world.timeline(),
        vec!["uhid:create"],
        "上电窗口不产生任何输入/销毁/重建"
    );

    // 流式开始:输入即刻流动
    world.push_read(ReadStep::Bytes(input_frame()));
    assert!(session.tick(&mut vendor).unwrap());
    assert_eq!(
        world.timeline(),
        vec!["uhid:create", "uhid:input"],
        "静默窗口不丢后续输入"
    );
}

// ---------------------------------------------------------------------------
// 会话结束:EOF / 读错误 / 外部 shutdown,都先停震后销毁,且幂等
// ---------------------------------------------------------------------------

#[test]
fn session_end_on_eof_stops_rumble_before_destroying_the_virtual_device() {
    let world = World::new();
    let mut session = Session::start(&world.backend).unwrap();
    let mut vendor = world.vendor();

    // 一帧输入后内核关闭读端:同拍内排空、结束、拆台
    world.push_read(ReadStep::Bytes(input_frame()));
    world.push_read(ReadStep::Eof);
    assert!(!session.tick(&mut vendor).unwrap(), "EOF 结束会话");

    assert_eq!(
        world.timeline(),
        vec![
            "uhid:create",
            "uhid:input",
            &format!("vendor:write {STOP_FRAME}"),
            "uhid:destroy",
        ],
        "拆台顺序:先写 05 0F 00 00 停震,后销毁虚拟设备"
    );
    assert!(session.is_finished());

    // 幂等:结束后的 tick 不再产生任何动作
    assert!(!session.tick(&mut vendor).unwrap());
    assert_eq!(world.timeline().len(), 4, "无重复停震、无重复销毁");
}

#[test]
fn unplug_read_error_tears_down_with_rumble_active_and_surfaces_the_error() {
    let world = World::new();
    let mut session = Session::start(&world.backend).unwrap();
    let mut vendor = world.vendor();

    // 第一拍:输入流动、游戏起震(左 0x64 右 0xC8)
    world.push_read(ReadStep::Bytes(input_frame()));
    world
        .kernel_events
        .lock()
        .unwrap()
        .push_back(UhidEvent::Output {
            rtype: 1,
            data: ds_output(0x01, 0xC8, 0x64),
        });
    assert!(session.tick(&mut vendor).unwrap());

    // 第二拍:拔线(ENODEV)——会话带着活动震动结束
    world.push_read(ReadStep::Err(io::Error::from_raw_os_error(19)));
    let outcome = session.tick(&mut vendor);
    assert_eq!(
        outcome.err().and_then(|err| err.raw_os_error()),
        Some(19),
        "拔线错误上抛供日志"
    );

    assert_eq!(
        world.timeline(),
        vec![
            "uhid:create",
            "uhid:input",
            "vendor:write 05 0f 64 c8 00 00 00 00 00 00 00 00",
            &format!("vendor:write {STOP_FRAME}"),
            "uhid:destroy",
        ],
        "震动活动中的拔线:停震帧照写(尽力),顺序仍是先停震后销毁"
    );
    assert!(session.is_finished());
}

#[test]
fn shutdown_request_tears_down_mid_stream_and_is_idempotent() {
    let world = World::new();
    let mut session = Session::start(&world.backend).unwrap();
    let mut vendor = world.vendor();

    // 流动中的会话收到停机请求(SIGTERM 路径)
    world.push_read(ReadStep::Bytes(input_frame()));
    assert!(session.tick(&mut vendor).unwrap());

    session.shutdown(&mut vendor);
    assert_eq!(
        world.timeline(),
        vec![
            "uhid:create",
            "uhid:input",
            &format!("vendor:write {STOP_FRAME}"),
            "uhid:destroy",
        ]
    );
    assert!(session.is_finished());

    // 停机后的 tick 与重复 shutdown 都是空操作
    assert!(!session.tick(&mut vendor).unwrap());
    session.shutdown(&mut vendor);
    assert_eq!(world.timeline().len(), 4);
}
