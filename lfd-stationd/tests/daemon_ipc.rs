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
fn sleep_set_command_writes_f2_02_minutes_through_the_shared_handle() {
    let w = world();
    let script = w.plug([]);

    let response = w.ipc.handle(Request::SleepSet { minutes: 30 });
    assert!(matches!(response, Response::Ok(_)), "{response:?}");
    // 与 CLI sleep 同一对字节:05 F2 02 <t>,只写不等应答(写路径无回显)
    assert_eq!(
        script.sent(),
        [vec![0x05, 0xf2, 0x02, 30, 0, 0, 0, 0, 0, 0, 0, 0]],
        "sleep_set 必须经共享句柄发出 05 F2 02 30 零填充 12 字节"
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
        Request::SleepSet { minutes: 5 },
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

// ---------------------------------------------------------------------------
// LCD 上传(M4-4 工单 03):lcd_upload 启动 + lcd_status 进度
// ---------------------------------------------------------------------------

use lfd_stationd::lcd_upload::{UploadLauncher, UploadPhase, UploadSnapshot};

/// 假启动器:记录启动参数、可脚本化忙态/失败;cancel 计数(工单 03
/// W2 的 lcd_cancel 派发)。
struct FakeLauncher {
    serve: Mutex<Option<UploadSnapshot>>,
    launched: Mutex<Vec<usize>>,
    fail_launch: Mutex<Option<String>>,
    cancelled: std::sync::atomic::AtomicU32,
}

impl FakeLauncher {
    fn new() -> Self {
        Self {
            serve: Mutex::new(None),
            launched: Mutex::new(Vec::new()),
            fail_launch: Mutex::new(None),
            cancelled: std::sync::atomic::AtomicU32::new(0),
        }
    }

    fn launched_frames(&self) -> Vec<usize> {
        self.launched.lock().unwrap().clone()
    }

    fn cancel_count(&self) -> u32 {
        self.cancelled.load(std::sync::atomic::Ordering::Relaxed)
    }
}

impl UploadLauncher for FakeLauncher {
    fn launch(
        &self,
        _shared: Arc<SharedVendor>,
        animation: lfd_station_screen::Animation,
    ) -> Result<(), String> {
        if let Some(err) = self.fail_launch.lock().unwrap().clone() {
            return Err(err);
        }
        self.launched.lock().unwrap().push(animation.frames.len());
        Ok(())
    }

    fn snapshot(&self) -> UploadSnapshot {
        self.serve.lock().unwrap().clone().unwrap_or_default()
    }

    fn cancel(&self) -> Result<(), String> {
        let active = self
            .serve
            .lock()
            .unwrap()
            .clone()
            .is_some_and(|snapshot| snapshot.phase.is_active());
        if active {
            self.cancelled
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            Ok(())
        } else {
            Err("当前没有进行中的 LCD 上传".to_string())
        }
    }
}

/// 带假启动器的世界。
fn lcd_world(launcher: Arc<FakeLauncher>) -> (World, Arc<FakeLauncher>) {
    let clock = FakeClock::default();
    let core = StatusCore::new(Box::new(clock.clone()));
    let ipc = DaemonIpc::with_uploads(
        Arc::clone(&core),
        Arc::new(lfd_stationd::ipc::DeviceSlot::new()),
        Arc::clone(&launcher) as Arc<dyn UploadLauncher>,
    );
    (World { core, clock, ipc }, launcher)
}

#[test]
fn lcd_request_forms_parse_with_path_and_status() {
    assert_eq!(
        Request::parse(r#"{"type":"lcd_upload","path":"/tmp/wall.png"}"#).unwrap(),
        Request::LcdUpload {
            path: "/tmp/wall.png".into()
        }
    );
    assert_eq!(
        Request::parse(r#"{"type":"lcd_status"}"#).unwrap(),
        Request::LcdStatus
    );
    // lcd_cancel(工单 03 W2):卡死可取消
    assert_eq!(
        Request::parse(r#"{"type":"lcd_cancel"}"#).unwrap(),
        Request::LcdCancel
    );
    // lcd_upload 缺 path 报人话
    assert!(
        Request::parse(r#"{"type":"lcd_upload"}"#)
            .unwrap_err()
            .contains("path")
    );
}

/// lcd_cancel 派发:进行中 → 请求到达启动器,应答人话指路 lcd_status;
/// 无进行中上传 → 人话报错。
#[test]
fn lcd_cancel_reaches_the_launcher_when_a_upload_is_active() {
    let launcher = Arc::new(FakeLauncher::new());
    *launcher.serve.lock().unwrap() = Some(UploadSnapshot {
        phase: UploadPhase::Uploading,
        frame: 1,
        frames_total: 1,
        packet: 3,
        packets_total: 985,
        step: "data",
        error: None,
    });
    let (w, launcher) = lcd_world(Arc::clone(&launcher));

    let data = ok_data(w.ipc.handle(Request::LcdCancel));

    assert!(data.dump().contains("取消"), "{}", data.dump());
    assert!(
        data.dump().contains("lcd_status"),
        "应答指路终态查询:{}",
        data.dump()
    );
    assert_eq!(launcher.cancel_count(), 1, "取消必须到达启动器");
}

#[test]
fn lcd_cancel_without_an_active_upload_gets_a_friendly_error() {
    let launcher = Arc::new(FakeLauncher::new()); // idle 快照
    let (w, launcher) = lcd_world(launcher);

    match w.ipc.handle(Request::LcdCancel) {
        Response::Err(message) => assert!(message.contains("没有"), "{message}"),
        Response::Ok(_) => panic!("无进行中上传必须报错"),
    }
    assert_eq!(launcher.cancel_count(), 0);
}

#[test]
fn lcd_status_serves_the_idle_snapshot_golden() {
    let launcher = Arc::new(FakeLauncher::new());
    let (w, _launcher) = lcd_world(launcher);
    assert_eq!(
        ok_data(w.ipc.handle(Request::LcdStatus)).dump(),
        "{\"active\":false,\"state\":\"idle\",\"frame\":0,\"frames_total\":0,\
         \"packet\":0,\"packets_total\":0,\"step\":\"idle\",\"error\":null}"
    );
}

#[test]
fn lcd_status_reports_mid_upload_progress() {
    let launcher = Arc::new(FakeLauncher::new());
    *launcher.serve.lock().unwrap() = Some(UploadSnapshot {
        phase: UploadPhase::Uploading,
        frame: 2,
        frames_total: 35,
        packet: 100,
        packets_total: 985,
        step: "data",
        error: None,
    });
    let (w, _launcher) = lcd_world(launcher);
    let dumped = ok_data(w.ipc.handle(Request::LcdStatus)).dump();
    assert_eq!(
        dumped,
        "{\"active\":true,\"state\":\"uploading\",\"frame\":2,\"frames_total\":35,\
         \"packet\":100,\"packets_total\":985,\"step\":\"data\",\"error\":null}"
    );
}

#[test]
fn lcd_upload_without_a_device_errors_before_reading_the_file() {
    let launcher = Arc::new(FakeLauncher::new());
    let (w, launcher) = lcd_world(Arc::clone(&launcher));
    match w.ipc.handle(Request::LcdUpload {
        path: "/nonexistent/wall.png".into(),
    }) {
        Response::Err(message) => assert!(message.contains("不在位"), "{message}"),
        Response::Ok(_) => panic!("无设备必须报错"),
    }
    assert!(launcher.launched_frames().is_empty());
}

#[test]
fn lcd_upload_rejects_while_another_upload_is_active() {
    let launcher = Arc::new(FakeLauncher::new());
    *launcher.serve.lock().unwrap() = Some(UploadSnapshot {
        phase: UploadPhase::Uploading,
        frame: 1,
        frames_total: 35,
        packet: 1,
        packets_total: 985,
        step: "data",
        error: None,
    });
    let (w, launcher) = lcd_world(Arc::clone(&launcher));
    let _script = w.plug([]);
    match w.ipc.handle(Request::LcdUpload {
        path: "/tmp/whatever.png".into(),
    }) {
        Response::Err(message) => {
            assert!(message.contains("进行中"), "{message}");
            assert!(message.contains("lcd_status"), "{message}");
        }
        Response::Ok(_) => panic!("上传进行中必须拒绝新上传"),
    }
    assert!(launcher.launched_frames().is_empty());
}

/// 生成一张 2×2 PNG 到临时文件,返回路径。
fn write_tiny_png(tag: &str) -> std::path::PathBuf {
    use image::ImageFormat;
    let img = image::RgbImage::from_fn(2, 2, |x, y| image::Rgb([x as u8 * 40, y as u8 * 60, 128]));
    let path = std::env::temp_dir().join(format!(
        "lfd-stationd-lcd-ipc-{tag}-{}.png",
        std::process::id()
    ));
    img.save_with_format(&path, ImageFormat::Png).unwrap();
    path
}

#[test]
fn lcd_upload_reads_converts_and_launches_exactly_once() {
    let launcher = Arc::new(FakeLauncher::new());
    let (w, launcher) = lcd_world(Arc::clone(&launcher));
    let _script = w.plug([]);
    let png = write_tiny_png("ok");

    let data = ok_data(w.ipc.handle(Request::LcdUpload {
        path: png.display().to_string(),
    }));
    assert!(data.dump().contains("上传已开始"), "{}", data.dump());
    assert!(
        data.dump().contains("lcd_status"),
        "文案指路进度查询:{}",
        data.dump()
    );
    assert_eq!(launcher.launched_frames(), vec![1], "2×2 PNG = 1 帧");
    let _ = std::fs::remove_file(png);
}

#[test]
fn lcd_upload_rejects_undecodable_files_with_a_friendly_error() {
    let launcher = Arc::new(FakeLauncher::new());
    let (w, launcher) = lcd_world(launcher);
    let _script = w.plug([]);
    let path =
        std::env::temp_dir().join(format!("lfd-stationd-lcd-ipc-bad-{}", std::process::id()));
    std::fs::write(&path, b"not an image at all").unwrap();

    match w.ipc.handle(Request::LcdUpload {
        path: path.display().to_string(),
    }) {
        Response::Err(message) => assert!(message.contains("图像"), "{message}"),
        Response::Ok(_) => panic!("坏图像必须报错"),
    }
    assert!(launcher.launched_frames().is_empty());
    let _ = std::fs::remove_file(path);
}

// ---------------------------------------------------------------------------
// mode 命令族(工单 03 W3):三态查询 + "为什么不在位"原因 + 一键切回。
// mode 机器(detect_mode/run_mode_dinput)自 CLI 下沉到 lfd_stationd::mode,
// CLI 测试继续经 re-export 覆盖;这里的假 usbfs 断言派发面与 A5 17 金样本。
// ---------------------------------------------------------------------------

use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};

use lfd_stationd::usbfs::{DINPUT_PID, DINPUT_VID, UsbDevice, UsbFs, XINPUT_PID, XINPUT_VID};

/// 假 usbfs 总线:两个 VID:PID 的在位状态可脚本,open/detach/claim 调用
/// 序与 OUT 帧全记录(mode 命令的接缝假件,同 CLI tests/mode.rs 纪律)。
struct ModeBus {
    log: Arc<ModeBusLog>,
    dinput: AtomicBool,
    xinput: AtomicBool,
}

/// 总线与句柄共享的调用记录。
#[derive(Default)]
struct ModeBusLog {
    calls: Mutex<Vec<&'static str>>,
    writes: Mutex<Vec<Vec<u8>>>,
}

impl ModeBusLog {
    fn record(&self, call: &'static str) {
        self.calls.lock().unwrap().push(call);
    }

    fn calls(&self) -> Vec<&'static str> {
        self.calls.lock().unwrap().clone()
    }

    fn writes(&self) -> Vec<Vec<u8>> {
        self.writes.lock().unwrap().clone()
    }
}

impl ModeBus {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            log: Arc::new(ModeBusLog::default()),
            dinput: AtomicBool::new(false),
            xinput: AtomicBool::new(false),
        })
    }

    fn set_present(&self, dinput: bool, xinput: bool) {
        self.dinput.store(dinput, AtomicOrdering::Relaxed);
        self.xinput.store(xinput, AtomicOrdering::Relaxed);
    }

    fn calls(&self) -> Vec<&'static str> {
        self.log.calls()
    }
}

/// 假总线上打开的句柄:detach/claim/write 记回共享日志。
struct ModeBusHandle {
    log: Arc<ModeBusLog>,
}

impl UsbDevice for ModeBusHandle {
    fn detach_kernel_driver(&mut self) -> io::Result<()> {
        self.log.record("detach");
        Ok(())
    }
    fn claim_interface(&mut self) -> io::Result<()> {
        self.log.record("claim");
        Ok(())
    }
    fn write_urb(&mut self, data: &[u8]) -> io::Result<()> {
        self.log.record("write");
        self.log.writes.lock().unwrap().push(data.to_vec());
        Ok(())
    }
    fn read_urb(&mut self, _timeout: Duration) -> io::Result<Vec<u8>> {
        Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "假总线:模式切换不等应答",
        ))
    }
}

impl UsbFs for ModeBus {
    fn present(&self, vid: u16, pid: u16) -> bool {
        if (vid, pid) == (DINPUT_VID, DINPUT_PID) {
            self.dinput.load(AtomicOrdering::Relaxed)
        } else {
            self.xinput.load(AtomicOrdering::Relaxed)
        }
    }

    fn open(&self, vid: u16, pid: u16) -> io::Result<Box<dyn UsbDevice>> {
        if (vid, pid) == (XINPUT_VID, XINPUT_PID) && self.xinput.load(AtomicOrdering::Relaxed) {
            self.log.record("open");
            return Ok(Box::new(ModeBusHandle {
                log: Arc::clone(&self.log),
            }));
        }
        Err(io::Error::new(
            io::ErrorKind::NotFound,
            "假总线:该 VID:PID 不在位",
        ))
    }
}

/// mode 命令的世界:假 usbfs 总线 + 可脚本 lcd 快照的假启动器。
fn mode_world(bus: Arc<ModeBus>, snapshot: Option<UploadSnapshot>) -> World {
    let launcher = Arc::new(FakeLauncher::new());
    if let Some(snapshot) = snapshot {
        *launcher.serve.lock().unwrap() = Some(snapshot);
    }
    let clock = FakeClock::default();
    let core = StatusCore::new(Box::new(clock.clone()));
    let ipc = DaemonIpc::with_parts(
        Arc::clone(&core),
        Arc::new(lfd_stationd::ipc::DeviceSlot::new()),
        Arc::clone(&launcher) as Arc<dyn UploadLauncher>,
        bus as Arc<dyn UsbFs>,
    );
    World { core, clock, ipc }
}

/// 上传进行中的快照(mode 查询的"别打断上传"分支)。
fn uploading_snapshot() -> UploadSnapshot {
    UploadSnapshot {
        phase: UploadPhase::Uploading,
        frame: 1,
        frames_total: 1,
        packet: 3,
        packets_total: 985,
        step: "data",
        error: None,
    }
}

/// needs_replug 终态快照(mode 查询的"上传中断需重置"分支)。
fn needs_replug_snapshot() -> UploadSnapshot {
    UploadSnapshot {
        phase: UploadPhase::NeedsReplug,
        frame: 1,
        frames_total: 1,
        packet: 0,
        packets_total: 985,
        step: "data",
        error: Some("上传已完成,但手柄未切回 DInput 模式".to_string()),
    }
}

/// 解析金样本:mode 查询无 target;target=dinput 切回;target=xinput 人话
/// 拒绝并指路 CLI;其它 target 人话拒绝。
#[test]
fn mode_requests_parse_with_query_default_and_dinput_target() {
    assert_eq!(
        Request::parse(r#"{"type":"mode"}"#).unwrap(),
        Request::ModeQuery
    );
    assert_eq!(
        Request::parse(r#"{"type":"mode","target":"dinput"}"#).unwrap(),
        Request::ModeDinput
    );
    let err = Request::parse(r#"{"type":"mode","target":"xinput"}"#).unwrap_err();
    assert!(
        err.contains("lfd-stationctl mode xinput"),
        "切走是 CLI 场景,错误要指路 CLI:{err}"
    );
    assert!(
        Request::parse(r#"{"type":"mode","target":"disco"}"#)
            .unwrap_err()
            .contains("dinput")
    );
}

/// 查询:DInput 在位 → mode=dinput/reason=present,不给切回(金样本)。
#[test]
fn mode_query_reports_dinput_present() {
    let bus = ModeBus::new();
    bus.set_present(true, false);
    let w = mode_world(Arc::clone(&bus), None);

    assert_eq!(
        ok_data(w.ipc.handle(Request::ModeQuery)).dump(),
        "{\"mode\":\"dinput\",\"reason\":\"present\",\"hint\":\"手柄在 DInput 模式(04b4:2412,本套件全功能形态)\",\"can_switch_back\":false}"
    );
    assert!(bus.calls().is_empty(), "查询不得碰 usbfs 设备半边");
}

/// 查询:XInput 在位、无上传 → reason=xinput_mode + can_switch_back=true
/// (面板"一键切回"按钮的数据源)。
#[test]
fn mode_query_reports_xinput_mode_with_switch_back_available() {
    let bus = ModeBus::new();
    bus.set_present(false, true);
    let w = mode_world(Arc::clone(&bus), None);

    let data = ok_data(w.ipc.handle(Request::ModeQuery));
    assert!(
        data.dump().contains("\"mode\":\"xinput\""),
        "{}",
        data.dump()
    );
    assert!(
        data.dump().contains("\"reason\":\"xinput_mode\""),
        "{}",
        data.dump()
    );
    assert!(
        data.dump().contains("\"can_switch_back\":true"),
        "{}",
        data.dump()
    );
    assert!(
        data.dump().contains("XInput"),
        "hint 要点名模式与后果:{}",
        data.dump()
    );
}

/// 查询:上传进行中(XInput 在位)→ reason=uploading,不给切回(上传线程
/// 占着 XInput 通道,面板不得显示按钮)。
#[test]
fn mode_query_reports_uploading_while_lcd_active() {
    let bus = ModeBus::new();
    bus.set_present(false, true);
    let w = mode_world(Arc::clone(&bus), Some(uploading_snapshot()));

    let data = ok_data(w.ipc.handle(Request::ModeQuery));
    assert!(
        data.dump().contains("\"reason\":\"uploading\"")
            && data.dump().contains("\"can_switch_back\":false"),
        "{}",
        data.dump()
    );
    assert!(
        data.dump().contains("上传"),
        "hint 要说明上传进行中、手柄暂时离线:{}",
        data.dump()
    );
}

/// 查询:lcd_status 终态 needs_replug(XInput 仍在位)→ reason=needs_replug,
/// 不给切回(daemon 的 A5 17 退回已失败过,提示拔插)。
#[test]
fn mode_query_reports_needs_replug_from_lcd_terminal_state() {
    let bus = ModeBus::new();
    bus.set_present(false, true);
    let w = mode_world(Arc::clone(&bus), Some(needs_replug_snapshot()));

    let data = ok_data(w.ipc.handle(Request::ModeQuery));
    assert!(
        data.dump().contains("\"reason\":\"needs_replug\"")
            && data.dump().contains("\"can_switch_back\":false"),
        "{}",
        data.dump()
    );
    assert!(
        data.dump().contains("拔插"),
        "needs_replug 的 hint 要提示拔插:{}",
        data.dump()
    );
}

/// 查询:两种 VID:PID 都不在、无上传 → mode=absent(真不在位)。
#[test]
fn mode_query_reports_absent_when_nothing_on_the_bus() {
    let bus = ModeBus::new();
    let w = mode_world(Arc::clone(&bus), None);

    let data = ok_data(w.ipc.handle(Request::ModeQuery));
    assert!(
        data.dump().contains("\"mode\":\"absent\"")
            && data.dump().contains("\"reason\":\"absent\""),
        "{}",
        data.dump()
    );
}

/// 切回:XInput 在位 → usbfs 调用序 open → detach → claim → write,唯一
/// 一帧 A5 17 零填充 15 字节(协议金样本,crc=BC;与 CLI 等价的下沉机器)。
#[test]
fn mode_dinput_sends_the_a5_17_frame_golden_via_the_sunken_machine() {
    let bus = ModeBus::new();
    bus.set_present(false, true);
    let w = mode_world(Arc::clone(&bus), None);

    let data = ok_data(w.ipc.handle(Request::ModeDinput));

    let log = &bus.log;
    assert_eq!(
        log.calls(),
        ["open", "detach", "claim", "write"],
        "usbfs 调用序:open → detach xpad → claim interface 0 → 写一帧"
    );
    assert_eq!(
        log.writes(),
        [vec![
            0xA5, 0x17, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, // 零填充 args
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, //
            0xBC, // crc = sum(bytes[0..13]) & 0xFF
        ]],
        "出帧必须是 A5 17 零填充 15 字节(协议金样本)"
    );
    assert!(
        data.dump().contains("已发送切换") && data.dump().contains("自动接管"),
        "应答与 CLI 等价(已发送 + 守护进程自动接管):{}",
        data.dump()
    );
}

/// 切回:已是 DInput → 幂等 Ok 提示,不碰 usbfs。
#[test]
fn mode_dinput_is_a_noop_when_already_dinput() {
    let bus = ModeBus::new();
    bus.set_present(true, false);
    let w = mode_world(Arc::clone(&bus), None);

    let data = ok_data(w.ipc.handle(Request::ModeDinput));
    assert!(
        data.dump().contains("已是 DInput") && data.dump().contains("无需切换"),
        "{}",
        data.dump()
    );
    assert!(bus.log.calls().is_empty());
}

/// 切回:不在位 → 人话错误,不碰 usbfs。
#[test]
fn mode_dinput_errors_in_plain_language_when_pad_absent() {
    let bus = ModeBus::new();
    let w = mode_world(Arc::clone(&bus), None);

    match w.ipc.handle(Request::ModeDinput) {
        Response::Err(message) => {
            assert!(
                message.contains("不在位") && message.contains("USB"),
                "{message}"
            )
        }
        Response::Ok(_) => panic!("不在位必须报错"),
    }
    assert!(bus.log.calls().is_empty());
}

/// 切回:上传进行中 → 人话拒绝,不碰 usbfs(XInput 通道被上传线程占用,
/// 此时切回会与上传线程抢设备)。
#[test]
fn mode_dinput_is_rejected_while_an_lcd_upload_is_active() {
    let bus = ModeBus::new();
    bus.set_present(false, true);
    let w = mode_world(Arc::clone(&bus), Some(uploading_snapshot()));

    match w.ipc.handle(Request::ModeDinput) {
        Response::Err(message) => assert!(message.contains("上传"), "{message}"),
        Response::Ok(_) => panic!("上传进行中必须拒绝切回"),
    }
    assert!(bus.log.calls().is_empty(), "拒绝分支不得碰 usbfs");
}
