//! daemon_ipc 接缝(M4-3 工单 01):socket 请求的真实执行面。
//!
//! 设备会话与计数走注入(`DaemonStatus`/`DeviceSlot` + 假时钟),全部
//! 假件不碰硬件:status 快照两态、info 60s 缓存与插拔清缓存、led 命令
//! 经共享句柄发出的帧字节、rumble 一发两帧、无设备时的人话错误。

use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use lfd_station_protocol::command::CMD_GET_DEVICE_INFO;
use lfd_stationd::ipc::{DaemonIpc, IpcHandler, Request, Response};
use lfd_stationd::json::Json;
use lfd_stationd::shared_device::SharedVendor;
use lfd_stationd::status::{Clock, DaemonStatus, StatusCore};

// ---------------------------------------------------------------------------
// 假件:可投帧的假设备、步进假时钟
// ---------------------------------------------------------------------------

struct FakeDevice {
    incoming: Arc<Mutex<VecDeque<Vec<u8>>>>,
    written: Arc<Mutex<Vec<Vec<u8>>>>,
}

#[derive(Clone)]
struct DeviceScript {
    incoming: Arc<Mutex<VecDeque<Vec<u8>>>>,
    written: Arc<Mutex<Vec<Vec<u8>>>>,
}

impl DeviceScript {
    fn push(&self, frame: Vec<u8>) {
        self.incoming.lock().unwrap().push_back(frame);
    }

    fn sent(&self) -> Vec<Vec<u8>> {
        self.written.lock().unwrap().clone()
    }
}

impl FakeDevice {
    fn empty() -> (Self, DeviceScript) {
        Self::with([])
    }

    fn with(frames: impl IntoIterator<Item = Vec<u8>>) -> (Self, DeviceScript) {
        let incoming = Arc::new(Mutex::new(frames.into_iter().collect::<VecDeque<_>>()));
        let written = Arc::new(Mutex::new(Vec::new()));
        (
            Self {
                incoming: Arc::clone(&incoming),
                written: Arc::clone(&written),
            },
            DeviceScript { incoming, written },
        )
    }
}

impl Read for FakeDevice {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self.incoming.lock().unwrap().pop_front() {
            Some(frame) => {
                buf[..frame.len()].copy_from_slice(&frame);
                Ok(frame.len())
            }
            None => Err(io::Error::new(io::ErrorKind::WouldBlock, "无数据")),
        }
    }
}

impl Write for FakeDevice {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.written.lock().unwrap().push(buf.to_vec());
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// 步进时钟:毫秒计数由测试拨动。
#[derive(Clone, Default)]
struct FakeClock(Arc<Mutex<u64>>);

impl FakeClock {
    fn advance(&self, ms: u64) {
        *self.0.lock().unwrap() += ms;
    }
}

impl Clock for FakeClock {
    fn now_ms(&self) -> u64 {
        *self.0.lock().unwrap()
    }
}

/// 一台有线 Apex 4 的 236 应答(布局照抄协议侧 DeviceInfo 偏移表)。
fn info_reply() -> Vec<u8> {
    let mut f = [0u8; 32];
    f[0] = 0x04;
    f[3] = 84; // DeviceType = Apex 4
    f[5..9].copy_from_slice(&[0x1a, 0x2b, 0x3c, 0x4d]);
    f[9] = 0x36;
    f[10] = 0x68; // 固件 6.8.3.6
    f[11] = 5; // 电量 5 级
    f[12] = 2; // CPU wch ch573
    f[13] = 1; // 有线
    f[14] = 2; // 传感器
    f[15] = CMD_GET_DEVICE_INFO; // 回显
    f.to_vec()
}

/// 组一个假件世界:注入时钟的 StatusCore + 空的设备登记处。
struct World {
    core: Arc<StatusCore>,
    clock: FakeClock,
    ipc: DaemonIpc,
}

fn world() -> World {
    let clock = FakeClock::default();
    let core = StatusCore::new(Box::new(clock.clone()));
    let ipc = DaemonIpc::new(Arc::clone(&core));
    World { core, clock, ipc }
}

impl World {
    /// 插上一台假设备:会话在位,236 应答按需投喂。
    fn plug(&self, frames: impl IntoIterator<Item = Vec<u8>>) -> DeviceScript {
        let (device, script) = FakeDevice::with(frames);
        self.ipc.devices().install(Box::new(device));
        self.core.session_attached();
        script
    }
}

fn ok_data(response: Response) -> Json {
    match response {
        Response::Ok(data) => data,
        Response::Err(message) => panic!("预期 ok 响应,得到错误:{message}"),
    }
}

// ---------------------------------------------------------------------------
// status:两态、缓存、插拔清缓存
// ---------------------------------------------------------------------------

#[test]
fn status_without_a_device_reports_the_absent_snapshot() {
    let w = world();
    assert_eq!(
        ok_data(w.ipc.handle(Request::Status)).dump(),
        "{\"schema\":1,\"version\":\"0.1.0\",\"device_present\":false,\"connection\":null,\
         \"battery_level\":null,\"battery_charging\":null,\"firmware\":null,\
         \"cpu_type\":null,\"relay_hz\":0,\"imu_streaming\":false}"
    );
}

#[test]
fn status_with_a_device_queries_info_once_then_serves_from_cache() {
    let w = world();
    let script = w.plug([info_reply()]);

    let first = ok_data(w.ipc.handle(Request::Status));
    assert!(
        first.dump().contains("\"device_present\":true"),
        "{}",
        first.dump()
    );
    assert!(
        first.dump().contains("\"firmware\":\"6.8.3.6\""),
        "{}",
        first.dump()
    );
    assert!(first.dump().contains("\"relay_hz\":0"), "{}", first.dump());
    assert_eq!(script.sent().len(), 1, "首次 status 发一条 05 EC");

    // TTL 内的再次询问:命中缓存,不再发命令
    w.clock.advance(30_000);
    let second = ok_data(w.ipc.handle(Request::Status));
    assert_eq!(second, first, "缓存期内快照不变");
    assert_eq!(script.sent().len(), 1, "缓存期内不再发 05 EC");

    // TTL 过期:重新询问设备(应答提前投喂,transact 轮询等它)
    w.clock.advance(31_000);
    script.push(info_reply());
    ok_data(w.ipc.handle(Request::Status));
    assert_eq!(script.sent().len(), 2, "过期后重新发 05 EC");
}

#[test]
fn replugging_clears_the_info_cache() {
    let w = world();
    let script = w.plug([info_reply()]);
    ok_data(w.ipc.handle(Request::Status));
    assert_eq!(script.sent().len(), 1);

    // 拔插事件:缓存必须失效,新会话的 status 重新询问
    w.core.session_detached();
    let script2 = w.plug([]);
    script2.push(info_reply());
    let third = ok_data(w.ipc.handle(Request::Status));
    assert!(third.dump().contains("\"device_present\":true"));
    assert_eq!(script2.sent().len(), 1, "插回后重新发 05 EC");
}

#[test]
fn relay_rate_counts_streamed_input_frames() {
    let w = world();
    let _script = w.plug([]);
    for _ in 0..5 {
        w.core.input_frame();
        w.clock.advance(10);
    }
    let dumped = ok_data(w.ipc.handle(Request::Status)).dump();
    assert!(dumped.contains("\"relay_hz\":5"), "{dumped}");
}

// ---------------------------------------------------------------------------
// 命令:led 帧字节、rumble 两帧、info 刷新、无设备错误
// ---------------------------------------------------------------------------

#[test]
fn led_command_writes_start_plus_parcels_through_the_shared_handle() {
    let w = world();
    // 设备对整条写事务回 ack:头包 + 50 块(实测全回 231,笔记 06 §4)
    let mut acks = Vec::new();
    for i in 0..=50u8 {
        let mut f = [0u8; 32];
        f[0] = 0x04;
        f[3] = i; // 序号不作要求(0=头包形态,其余任意)
        f[15] = 231; // 写应答族
        acks.push(f.to_vec());
    }
    let script = w.plug(acks);

    let response = w.ipc.handle(Request::Led {
        preset: "on".into(),
        colors: vec!["#ff0000".into()],
        speed: 50,
        brightness: 50,
        slot: 0,
    });
    assert!(matches!(response, Response::Ok(_)), "{response:?}");

    let sent = script.sent();
    assert_eq!(sent.len(), 51, "1 个 start + 50 个 data");
    // start 帧:05 E7 00 32 零填充 14 字节
    assert_eq!(
        sent[0],
        vec![0x05, 0xe7, 0x00, 0x32, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
    );
    // 第 1 块装载 on 单色 blob 的头部前 10 字节
    assert_eq!(
        sent[1],
        vec![
            0x05, 0x33, 0x00, 0x02, 0x00, 0x00, 0x00, 0x32, 0x32, 0x04, 0x05, 0xff, 0xa0, 0x00
        ]
    );
}

#[test]
fn rumble_command_sends_a_pulse_then_a_stop_frame() {
    let w = world();
    let script = w.plug([]);

    let response = w.ipc.handle(Request::Rumble {
        left: 0x64,
        right: 0xc8,
        duration_ms: 0,
    });
    assert!(matches!(response, Response::Ok(_)), "{response:?}");
    assert_eq!(
        script.sent(),
        vec![
            vec![0x05, 0x0f, 0x64, 0xc8, 0, 0, 0, 0, 0, 0, 0, 0],
            vec![0x05, 0x0f, 0x00, 0x00, 0, 0, 0, 0, 0, 0, 0, 0],
        ],
        "一发一收:强度帧后跟停震帧"
    );
}

#[test]
fn info_refresh_forces_a_fresh_query_and_returns_the_fields() {
    let w = world();
    let script = w.plug([]);
    // info 命令必须无条件刷新(应答提前投喂)
    script.push(info_reply());
    let data = ok_data(w.ipc.handle(Request::Info));
    assert_eq!(
        data.dump(),
        "{\"device_type\":84,\"connection\":1,\"battery_level\":5,\
         \"battery_charging\":false,\"firmware\":\"6.8.3.6\",\"cpu_type\":2}"
    );
    assert_eq!(script.sent().len(), 1, "info 命令发一条 05 EC");
    // 刷新后的 status 命中新缓存,不再发帧
    ok_data(w.ipc.handle(Request::Status));
    assert_eq!(script.sent().len(), 1);
}

#[test]
fn commands_without_a_device_return_a_friendly_error() {
    let w = world();
    for request in [
        Request::Led {
            preset: "off".into(),
            colors: vec![],
            speed: 50,
            brightness: 50,
            slot: 0,
        },
        Request::Rumble {
            left: 1,
            right: 1,
            duration_ms: 0,
        },
        Request::Info,
    ] {
        match w.ipc.handle(request) {
            Response::Err(message) => {
                assert!(message.contains("不在位"), "错误要点名设备不在:{message}")
            }
            Response::Ok(_) => panic!("无设备时命令必须报错"),
        }
    }
}

#[test]
fn led_request_with_bad_preset_is_rejected_before_touching_the_device() {
    let w = world();
    let script = w.plug([]);
    match w.ipc.handle(Request::Led {
        preset: "disco".into(),
        colors: vec![],
        speed: 50,
        brightness: 50,
        slot: 0,
    }) {
        Response::Err(message) => assert!(message.contains("未知预设"), "{message}"),
        Response::Ok(_) => panic!("非法预设必须报错"),
    }
    assert!(script.sent().is_empty(), "构造失败不该发任何帧");
}

// ---------------------------------------------------------------------------
// 设备登记处:安装/取走
// ---------------------------------------------------------------------------

#[test]
fn device_slot_hands_the_shared_handle_to_the_command_path() {
    use lfd_stationd::ipc::DeviceSlot;

    let slot = DeviceSlot::new();
    assert!(slot.shared().is_none(), "初始为空");
    let (device, _script) = FakeDevice::empty();
    let shared = SharedVendor::new(Box::new(device));
    slot.install_shared(Arc::clone(&shared));
    assert!(slot.shared().is_some(), "登记后可取");
    slot.take();
    assert!(slot.shared().is_none(), "取走后为空");
    // 已被取走后,残留的 Arc 仍可用(命令线程持着手柄走完事务)
    let _ = shared.transport(Duration::from_millis(1));
}
