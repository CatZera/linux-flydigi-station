//! 生命周期接缝(工单 07):事件脚本驱动的会话状态机测试。
//!
//! 假 hidraw(读脚本:静默/输入帧/EOF/读错误)+ 假 uhid 驱动共享一条
//! 时间线,把"会话结束 = 先写停震帧、后销毁虚拟设备"的顺序、静默窗口
//! 容忍、拔线恢复都钉在接缝上。真实睡眠唤醒/拔插/开关机循环属
//! 实机验收(docs/verified.md),这里覆盖等价的事件序列。

use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::sync::{Arc, Mutex};

use lfd_station_protocol::vendor_input::VendorInput;
use lfd_stationd::hid::{HidDevice, HidrawNode, HidrawSource};
use lfd_stationd::ipc::DeviceSlot;
use lfd_stationd::lifecycle::{LifecycleEvent, Session, Supervisor};
use lfd_stationd::status::{DaemonStatus, RealClock, StatusCore};
use lfd_stationd::uhid::{UhidBackend, UhidDevice, UhidEvent, VirtualDeviceParams};

mod common;

use common::{ReadScript, ReadStep, ScriptedReads};

// ---------------------------------------------------------------------------
// 假件:vendor 句柄(共享读脚本 + 写记录进时间线)与 uhid 后端,
// 共享一条时间线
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

/// 假 vendor 通道:读半边挂接共享脚本(读语义见 `common::ScriptedReads`),
/// write 全部记录进时间线。
struct ScriptedVendor {
    reads: ScriptedReads,
    timeline: Timeline,
}

impl ScriptedVendor {
    /// 挂接共享脚本与时间线(与监督者将来打开的句柄同一条流)。
    fn new(script: ReadScript, timeline: Timeline) -> Self {
        Self {
            reads: ScriptedReads::new(script),
            timeline,
        }
    }
}

impl Read for ScriptedVendor {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.reads.read(buf)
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
    /// 下一次 create 是否失败(模拟 /dev/uhid 无权限/缺失)。
    fail_create: std::cell::Cell<bool>,
}

impl UhidBackend for TimelineBackend {
    fn create(&self, _params: &VirtualDeviceParams) -> io::Result<Box<dyn UhidDevice>> {
        if self.fail_create.get() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "无权 /dev/uhid",
            ));
        }
        self.timeline.lock().unwrap().push("uhid:create".into());
        Ok(Box::new(TimelineDevice {
            timeline: Arc::clone(&self.timeline),
            kernel_events: Arc::clone(&self.kernel_events),
        }))
    }
}

/// 监听探活用的哑句柄:discover 打开即丢,不参与会话。
struct ProbeDevice;

impl Read for ProbeDevice {
    fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
        Ok(0)
    }
}

impl Write for ProbeDevice {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// 接口 2(vendor 0xFFA0)真实描述符,44 字节,逐字转抄 PROTOCOL.md 附录。
const IFACE2_VENDOR_FFA0: &[u8] = &[
    0x06, 0xa0, 0xff, 0x09, 0x01, 0xa1, 0x01, 0x09, 0x03, 0x85, 0x04, 0x15, 0x80, 0x25, 0x7f, 0x35,
    0x00, 0x45, 0xff, 0x75, 0x08, 0x95, 0x1f, 0x81, 0x02, 0x09, 0x05, 0x85, 0x05, 0x15, 0x80, 0x25,
    0x7f, 0x35, 0x00, 0x45, 0xff, 0x75, 0x08, 0x95, 0x1f, 0x91, 0x02, 0xc0,
];

fn vendor_node(name: &str) -> HidrawNode {
    HidrawNode {
        name: name.to_string(),
        dev_path: std::path::PathBuf::from(format!("/dev/{name}")),
        report_descriptor: IFACE2_VENDOR_FFA0.to_vec(),
    }
}

/// 假 hidraw 集合:当前在位节点可变(模拟拔插与节点漂移);
/// open() 给监听探活,open_nonblocking() 给会话(同一读脚本)。
struct ScriptedSource {
    node: std::cell::RefCell<Option<HidrawNode>>,
    reads: ReadScript,
    timeline: Timeline,
    fail_nonblocking: std::cell::Cell<bool>,
    open_calls: std::cell::Cell<usize>,
    open_nonblocking_calls: std::cell::Cell<usize>,
}

impl ScriptedSource {
    fn plug(&self, name: &str) {
        *self.node.borrow_mut() = Some(vendor_node(name));
    }

    fn unplug(&self) {
        *self.node.borrow_mut() = None;
    }
}

impl HidrawSource for ScriptedSource {
    fn nodes(&self) -> Vec<HidrawNode> {
        self.node.borrow().clone().into_iter().collect()
    }

    fn open(&self, _node: &HidrawNode) -> io::Result<Box<dyn HidDevice>> {
        self.open_calls.set(self.open_calls.get() + 1);
        Ok(Box::new(ProbeDevice))
    }

    fn open_nonblocking(&self, _node: &HidrawNode) -> io::Result<Box<dyn HidDevice>> {
        self.open_nonblocking_calls
            .set(self.open_nonblocking_calls.get() + 1);
        if self.fail_nonblocking.get() {
            return Err(io::Error::from_raw_os_error(13));
        }
        Ok(Box::new(ScriptedVendor::new(
            self.reads.clone(),
            Arc::clone(&self.timeline),
        )))
    }
}

/// 记录观测调用的假状态核(设备会话/计数走 trait 的注入侧)。
#[derive(Default, Clone)]
struct RecordingStatus {
    events: Arc<Mutex<Vec<String>>>,
}

impl RecordingStatus {
    fn events(&self) -> Vec<String> {
        self.events.lock().unwrap().clone()
    }
}

impl DaemonStatus for RecordingStatus {
    fn session_attached(&self) {
        self.events.lock().unwrap().push("attached".into());
    }
    fn session_detached(&self) {
        self.events.lock().unwrap().push("detached".into());
    }
    fn input_frame(&self) {
        self.events.lock().unwrap().push("frame".into());
    }
    fn record_input(&self, _input: &VendorInput, _raw: &[u8; 32]) {
        self.events.lock().unwrap().push("frame".into());
    }
    fn set_active_node(&self, node: Option<&str>) {
        self.events
            .lock()
            .unwrap()
            .push(format!("active_node:{node:?}"));
    }
    fn set_open_error(&self, node: &str, error: &str) {
        self.events
            .lock()
            .unwrap()
            .push(format!("open_error:{node}:{error}"));
    }
    fn set_uhid_error(&self, error: &str) {
        self.events
            .lock()
            .unwrap()
            .push(format!("uhid_error:{error}"));
    }
    fn clear_errors(&self) {
        self.events.lock().unwrap().push("clear_errors".into());
    }
}

/// 一个测试世界的全部假件。
struct World {
    timeline: Timeline,
    reads: ReadScript,
    kernel_events: Arc<Mutex<VecDeque<UhidEvent>>>,
    backend: TimelineBackend,
    source: ScriptedSource,
    status: RecordingStatus,
    devices: Arc<DeviceSlot>,
}

impl World {
    fn new() -> Self {
        let timeline: Timeline = Arc::new(Mutex::new(Vec::new()));
        let reads = ReadScript::default();
        let kernel_events = Arc::new(Mutex::new(VecDeque::new()));
        Self {
            source: ScriptedSource {
                node: std::cell::RefCell::new(None),
                reads: reads.clone(),
                timeline: Arc::clone(&timeline),
                fail_nonblocking: std::cell::Cell::new(false),
                open_calls: std::cell::Cell::new(0),
                open_nonblocking_calls: std::cell::Cell::new(0),
            },
            backend: TimelineBackend {
                timeline: Arc::clone(&timeline),
                kernel_events: Arc::clone(&kernel_events),
                fail_create: std::cell::Cell::new(false),
            },
            timeline: Arc::clone(&timeline),
            reads,
            kernel_events,
            status: RecordingStatus::default(),
            devices: Arc::new(DeviceSlot::new()),
        }
    }

    /// 按注入接线建监督者(状态核 + 设备登记处)。
    fn supervisor(&self) -> Supervisor<'_> {
        Supervisor::new(
            &self.source,
            &self.backend,
            Arc::new(self.status.clone()),
            Arc::clone(&self.devices),
        )
    }

    /// 观测记录(attached/detached/frame)。
    fn status_events(&self) -> Vec<String> {
        self.status.events()
    }

    /// 设备登记处(命令路径从这里取共享句柄)。
    fn devices(&self) -> Arc<DeviceSlot> {
        Arc::clone(&self.devices)
    }

    /// 当前的 vendor 句柄假件(与 supervisor 将来打开的同一脚本)。
    fn vendor(&self) -> ScriptedVendor {
        ScriptedVendor::new(self.reads.clone(), Arc::clone(&self.timeline))
    }

    fn push_read(&self, step: ReadStep) {
        self.reads.push(step);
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

// ---------------------------------------------------------------------------
// 守护进程监督者:发现→会话→拆台→再等,插拔/漂移/开关机事件序列
// ---------------------------------------------------------------------------

#[test]
fn daemon_waits_quietly_with_no_pad_for_a_long_idle() {
    // 手柄不在 ≥10 分钟实况的短时等价:1000 欍空轮询,无创建、无销毁、
    // 无事件、无累积(时间线为空 = 什么都没发生)
    let world = World::new();
    let mut supervisor = world.supervisor();

    for _ in 0..1000 {
        assert_eq!(supervisor.tick(false), None, "空转期间必须安静");
    }
    assert!(world.timeline().is_empty(), "空转无累积:无虚拟设备、无写入");
    assert!(supervisor.idle());
}

#[test]
fn recovers_from_unplug_with_node_renumbering() {
    // 拔插/开关机(节点号漂移)的完整序列:
    // hidraw5 会话 EOF 结束 → 拔掉(安静)→ 以 hidraw7 重枚举 → 新会话
    let world = World::new();
    let mut supervisor = world.supervisor();

    world.source.plug("hidraw5");
    world.push_read(ReadStep::Bytes(input_frame()));
    world.push_read(ReadStep::Eof);
    match supervisor.tick(false) {
        Some(LifecycleEvent::Attached { node }) => assert_eq!(node, "hidraw5"),
        other => panic!("接入必须报告 Attached,得到 {other:?}"),
    }
    assert!(!supervisor.idle());
    match supervisor.tick(false) {
        Some(LifecycleEvent::SessionEnded { error: None }) => {}
        other => panic!("EOF 后必须报告正常结束,得到 {other:?}"),
    }
    assert_eq!(
        world.timeline(),
        vec![
            "uhid:create",
            "uhid:input",
            &format!("vendor:write {STOP_FRAME}"),
            "uhid:destroy",
        ],
        "第一个会话干净拆台:先停震后销毁"
    );

    // 拔掉期间安静
    world.source.unplug();
    assert_eq!(supervisor.tick(false), None);

    // 重枚举为不同节点号:自动接入,恰好再建一台虚拟设备
    world.source.plug("hidraw7");
    world.push_read(ReadStep::Bytes(input_frame()));
    match supervisor.tick(false) {
        Some(LifecycleEvent::Attached { node }) => assert_eq!(node, "hidraw7"),
        other => panic!("重枚举后必须再次 Attached,得到 {other:?}"),
    }
    assert!(supervisor.tick(false).is_none(), "会话流动中安静");

    let timeline = world.timeline();
    assert_eq!(
        timeline,
        vec![
            "uhid:create",
            "uhid:input",
            &format!("vendor:write {STOP_FRAME}"),
            "uhid:destroy",
            "uhid:create",
            "uhid:input",
        ],
        "恢复 = 恰好一台新虚拟设备;无残留(旧设备已销毁)、无重复创建"
    );
}

#[test]
fn reattaches_when_the_pad_returns_under_the_same_node_name() {
    // 开关机后 hidraw 编号可能复用:同名节点回来也必须重新接入
    //(不重置监听状态的话,"在位未变"会把重枚举吞掉,守护进程僵死)
    let world = World::new();
    let mut supervisor = world.supervisor();

    world.source.plug("hidraw5");
    world.push_read(ReadStep::Eof);
    assert!(matches!(
        supervisor.tick(false),
        Some(LifecycleEvent::Attached { .. })
    ));
    assert!(matches!(
        supervisor.tick(false),
        Some(LifecycleEvent::SessionEnded { error: None })
    ));

    // 同名节点、新会话:必须再次 Attached,输入继续流动
    world.push_read(ReadStep::Bytes(input_frame()));
    match supervisor.tick(false) {
        Some(LifecycleEvent::Attached { node }) => assert_eq!(node, "hidraw5"),
        other => panic!("同名重枚举必须重新接入,得到 {other:?}"),
    }
    supervisor.tick(false);
    assert_eq!(
        world.timeline(),
        vec![
            "uhid:create",
            &format!("vendor:write {STOP_FRAME}"),
            "uhid:destroy",
            "uhid:create",
            "uhid:input"
        ]
    );
}

#[test]
fn open_failure_after_appear_is_reported_and_retried() {
    // 接入路径的失败(权限/竞态):报告一次 OpenFailed,保持空闲安静,
    // 下一拍重试;恢复后正常接入
    let world = World::new();
    let mut supervisor = world.supervisor();

    world.source.plug("hidraw5");
    world.source.fail_nonblocking.set(true);
    match supervisor.tick(false) {
        Some(LifecycleEvent::OpenFailed { node, error }) => {
            assert_eq!(node, "hidraw5");
            assert_eq!(error.raw_os_error(), Some(13));
        }
        other => panic!("打开失败必须报告 OpenFailed,得到 {other:?}"),
    }
    assert!(supervisor.idle(), "失败后回到空闲,不崩、不留半截会话");
    assert!(world.timeline().is_empty(), "失败路径不创建虚拟设备");

    // 权限到位:下一拍即接入
    world.source.fail_nonblocking.set(false);
    world.push_read(ReadStep::Bytes(input_frame()));
    assert!(matches!(
        supervisor.tick(false),
        Some(LifecycleEvent::Attached { .. })
    ));
    assert!(matches!(
        world.timeline().last().unwrap().as_str(),
        "uhid:create"
    ));
}

#[test]
fn virtual_device_failure_is_reported_and_retried() {
    // /dev/uhid 打不开(无权限/模块未装):报告 VirtualDeviceFailed,
    // 不持句柄、不建会话;恢复后正常接入
    let world = World::new();
    let mut supervisor = world.supervisor();

    world.source.plug("hidraw5");
    world.backend.fail_create.set(true);
    match supervisor.tick(false) {
        Some(LifecycleEvent::VirtualDeviceFailed { error }) => {
            assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        }
        other => panic!("虚拟设备创建失败必须报告,得到 {other:?}"),
    }
    assert!(supervisor.idle());

    world.backend.fail_create.set(false);
    world.push_read(ReadStep::Bytes(input_frame()));
    assert!(matches!(
        supervisor.tick(false),
        Some(LifecycleEvent::Attached { .. })
    ));
    assert!(matches!(
        world.timeline().last().unwrap().as_str(),
        "uhid:create"
    ));
}

#[test]
fn shutdown_tears_down_the_live_session_and_goes_idle() {
    // SIGTERM 路径:流动中的会话立即拆台(停震 + 销毁),监督者回到
    // 空闲;再次 tick(shutdown) 是空操作
    let world = World::new();
    let mut supervisor = world.supervisor();

    world.source.plug("hidraw5");
    world.push_read(ReadStep::Bytes(input_frame()));
    assert!(matches!(
        supervisor.tick(false),
        Some(LifecycleEvent::Attached { .. })
    ));
    assert!(supervisor.tick(false).is_none());

    assert!(matches!(
        supervisor.tick(true),
        Some(LifecycleEvent::SessionEnded { error: None })
    ));
    assert_eq!(
        world.timeline(),
        vec![
            "uhid:create",
            "uhid:input",
            &format!("vendor:write {STOP_FRAME}"),
            "uhid:destroy",
        ],
        "SIGTERM:先停震后销毁,无残留"
    );
    assert!(supervisor.idle());
    assert_eq!(supervisor.tick(true), None, "已空闲的停机是空操作");
}

// ---------------------------------------------------------------------------
// M4-3 工单 01:命令分时复用、状态观测接线
// ---------------------------------------------------------------------------

#[test]
fn socket_command_holding_the_handle_pauses_relay_ticks_without_ending_the_session() {
    // 命令路径持有共享句柄(transport 持锁)期间:中继拍整拍跳过,
    // 到达的输入不被中继(命令期间丢弃的另一半:没被读走也不积压误判),
    // 会话照常存活;命令结束(锁释放)后中继恢复,输入照常流动。
    let world = World::new();
    let mut supervisor = world.supervisor();
    world.source.plug("hidraw5");
    world.push_read(ReadStep::Bytes(input_frame()));
    assert!(matches!(
        supervisor.tick(false),
        Some(LifecycleEvent::Attached { .. })
    ));
    let shared = world.devices().shared().expect("接入后共享句柄已登记");

    let held = shared.transport(std::time::Duration::from_secs(30));
    world.push_read(ReadStep::Bytes(input_frame()));
    assert_eq!(supervisor.tick(false), None, "命令期间跳拍:安静");
    assert_eq!(world.timeline(), vec!["uhid:create"], "命令期间不中继输入");
    assert!(!supervisor.idle(), "会话未被命令打断结束");
    drop(held);

    assert_eq!(supervisor.tick(false), None);
    assert_eq!(
        world.timeline(),
        vec!["uhid:create", "uhid:input", "uhid:input"],
        "命令结束后积压输入照常中继"
    );
}

#[test]
fn relayed_input_frames_are_counted_into_the_status_sink() {
    let world = World::new();
    let mut supervisor = world.supervisor();
    world.source.plug("hidraw5");
    world.push_read(ReadStep::Bytes(input_frame()));
    world.push_read(ReadStep::Bytes(input_frame()));
    assert!(matches!(
        supervisor.tick(false),
        Some(LifecycleEvent::Attached { .. })
    ));
    supervisor.tick(false);
    assert_eq!(
        world.status_events(),
        vec!["clear_errors", "active_node:Some(\"hidraw5\")", "attached", "frame", "frame"],
        "接入报告一次,每帧输入各记一笔"
    );
}

#[test]
fn attach_and_detach_notify_the_status_sink_and_the_device_slot() {
    let world = World::new();
    let mut supervisor = world.supervisor();
    world.source.plug("hidraw5");
    world.push_read(ReadStep::Eof);
    assert!(matches!(
        supervisor.tick(false),
        Some(LifecycleEvent::Attached { .. })
    ));
    assert!(world.devices().shared().is_some(), "会话期间句柄在登记处");
    assert!(matches!(
        supervisor.tick(false),
        Some(LifecycleEvent::SessionEnded { error: None })
    ));
    assert_eq!(
        world.status_events(),
        vec![
            "clear_errors",
            "active_node:Some(\"hidraw5\")",
            "attached",
            "detached",
        ],
        "会话起止各通知一次(插拔清 info 缓存靠它)"
    );
    assert!(world.devices().shared().is_none(), "拆台后句柄从登记处取走");
}

#[test]
fn supervisor_never_calls_blocking_open_and_opens_nonblocking_once_per_attach() {
    let world = World::new();
    let mut supervisor = world.supervisor();
    world.source.plug("hidraw5");
    world.push_read(ReadStep::Bytes(input_frame()));

    assert!(matches!(
        supervisor.tick(false),
        Some(LifecycleEvent::Attached { .. })
    ));
    assert_eq!(world.source.open_calls.get(), 0, "不得调用阻塞 open()");
    assert_eq!(
        world.source.open_nonblocking_calls.get(),
        1,
        "每次接入只调用一次 open_nonblocking()"
    );
}

#[test]
fn command_reply_frames_are_not_counted_as_input_and_live_input_captures_decoded_state() {
    let world = World::new();
    let core = StatusCore::new(Box::new(RealClock::default()));
    let mut supervisor = Supervisor::new(
        &world.source,
        &world.backend,
        Arc::<StatusCore>::clone(&core),
        Arc::clone(&world.devices),
    );
    world.source.plug("hidraw5");

    // 构造一帧包含按键 A、HOME、M1..M4、摇杆、扳机、陀螺仪/加速度计的 0x04 输入帧
    let mut f = [0u8; 32];
    f[0] = 0x04;
    f[7] = 0x04 | 0x08 | 0x10 | 0x20; // M1..M4 (bits 3,5,4,2)
    f[8] = 0x08; // HOME
    f[9] = 0x10; // A
    f[17] = 0x40; // left_stick.x
    f[19] = 0xC0; // left_stick.y
    f[21] = 0x7F; // right_stick.x
    f[22] = 0x60; // right_stick.y
    f[23] = 128; // L2
    f[24] = 255; // R2
    f[11..13].copy_from_slice(&100i16.to_le_bytes()); // accel X
    f[13..15].copy_from_slice(&(-200i16).to_le_bytes()); // accel Y
    f[15..17].copy_from_slice(&980i16.to_le_bytes()); // accel Z (注意 980=0x03d4, low byte 0xd4 不在回显集)

    // 先放一条命令应答帧，再放一条真实输入帧
    world.push_read(ReadStep::Bytes(command_reply_frame()));
    world.push_read(ReadStep::Bytes(f.to_vec()));

    assert!(matches!(
        supervisor.tick(false),
        Some(LifecycleEvent::Attached { .. })
    ));
    supervisor.tick(false);

    let live = core.live_input();
    assert!(live.present);
    assert_eq!(live.seq, 1, "命令应答帧不得计入 input_seq");
    assert_eq!(live.active_node.as_deref(), Some("hidraw5"));
    assert_eq!(live.last_open_error, None);
    assert_eq!(live.last_uhid_error, None);
    let inp = live.input.expect("必须存在解码后的实时输入快照");
    for btn in ["A", "HOME", "LT", "RT", "M1", "M2", "M3", "M4"] {
        assert!(inp.pressed.contains(&btn.to_string()), "缺少按键 {btn}: {:?}", inp.pressed);
    }
    assert_eq!(inp.left_stick, [0x40, 0xC0]);
    assert_eq!(inp.right_stick, [0x7F, 0x60]);
    assert_eq!(inp.l2, 128);
    assert_eq!(inp.r2, 255);
    assert_eq!(inp.accel, [100, -200, 980]);
    assert_eq!(inp.raw_hex.len(), 64);
}

#[test]
fn open_failure_deduplicates_events_records_diagnostic_and_clears_on_attach() {
    let world = World::new();
    let core = StatusCore::new(Box::new(RealClock::default()));
    let mut supervisor = Supervisor::new(
        &world.source,
        &world.backend,
        Arc::<StatusCore>::clone(&core),
        Arc::clone(&world.devices),
    );
    world.source.plug("hidraw5");
    world.source.fail_nonblocking.set(true);

    // 首次失败发出 OpenFailed，并写入 last_open_error
    assert!(matches!(
        supervisor.tick(false),
        Some(LifecycleEvent::OpenFailed { .. })
    ));
    let live1 = core.live_input();
    assert!(
        live1
            .last_open_error
            .as_deref()
            .is_some_and(|s| s.contains("hidraw5")),
        "{:?}",
        live1.last_open_error
    );

    // 连续失败不重复发事件(抑制刷屏)
    assert_eq!(supervisor.tick(false), None);
    assert_eq!(supervisor.tick(false), None);

    // 权限恢复后清除错误并成功接入
    world.source.fail_nonblocking.set(false);
    assert!(matches!(
        supervisor.tick(false),
        Some(LifecycleEvent::Attached { .. })
    ));
    let live2 = core.live_input();
    assert!(live2.present);
    assert_eq!(live2.last_open_error, None);
    assert_eq!(live2.active_node.as_deref(), Some("hidraw5"));
}
