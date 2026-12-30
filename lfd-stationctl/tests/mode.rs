//! CLI 接缝——`lfd-stationctl mode` 对着假件跑:模式探测与双向切换的
//! 出帧/文案/错误分支(spec Testing Decisions #3,同 lcd_upload.rs 的
//! 纪律)。**测试绝不触碰真设备**:USB 总线用内嵌假件(记录 open/
//! detach/claim 调用序与 OUT 帧),DInput 命令通道用 FakeTransport。

use std::io;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use lfd_station_device::usbfs::{DINPUT_PID, DINPUT_VID, UsbDevice, UsbFs, XINPUT_PID, XINPUT_VID};

use lfd_stationctl::mode::{
    ModeWait, mode_usage, run_mode_dinput, run_mode_show, run_mode_xinput, xinput_precheck,
};
use lfd_stationctl::transport::FakeTransport;

// ---------------------------------------------------------------------------
// 假 USB 总线:present 脚本化、usbfs 调用序与 OUT 帧全部记录
// ---------------------------------------------------------------------------

/// 总线与句柄共享的调用记录(usbfs 是系统边界,断言 detach/claim 调用序)。
#[derive(Default)]
struct BusLog {
    calls: Mutex<Vec<&'static str>>,
    writes: Mutex<Vec<Vec<u8>>>,
}

impl BusLog {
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

/// 假总线:两个 VID:PID 的在位状态可脚本化翻转(--wait 回归测试用),
/// open/detach/claim 调用序与写出帧全记录(断言金样本)。
struct FakeBus {
    log: Arc<BusLog>,
    dinput: AtomicBool,
    xinput: AtomicBool,
    /// 第 k 次 present(DINPUT) 起返回真(0 = 恒按 dinput 标志)。
    dinput_from_present_call: AtomicU32,
    dinput_present_calls: AtomicU32,
    /// open 一律失败(权限/占用分支)。
    fail_open: bool,
}

impl FakeBus {
    fn calls(&self) -> Vec<&'static str> {
        self.log.calls()
    }

    fn writes(&self) -> Vec<Vec<u8>> {
        self.log.writes()
    }

    fn new() -> Arc<Self> {
        Arc::new(Self {
            log: Arc::new(BusLog::default()),
            dinput: AtomicBool::new(false),
            xinput: AtomicBool::new(false),
            dinput_from_present_call: AtomicU32::new(0),
            dinput_present_calls: AtomicU32::new(0),
            fail_open: false,
        })
    }
}

/// 假总线上打开的一个句柄(记录写回共享日志)。
struct FakeUsbDevice {
    log: Arc<BusLog>,
}

impl UsbDevice for FakeUsbDevice {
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

impl UsbFs for FakeBus {
    fn present(&self, vid: u16, pid: u16) -> bool {
        if (vid, pid) == (DINPUT_VID, DINPUT_PID) {
            let from = self.dinput_from_present_call.load(Ordering::Relaxed);
            if from != 0 {
                // 从第 from 次调用起恒真(回归测试只关心"会出现")
                let n = self.dinput_present_calls.fetch_add(1, Ordering::Relaxed) + 1;
                return n >= from;
            }
            return self.dinput.load(Ordering::Relaxed);
        }
        if (vid, pid) == (XINPUT_VID, XINPUT_PID) {
            return self.xinput.load(Ordering::Relaxed);
        }
        false
    }

    fn open(&self, vid: u16, pid: u16) -> io::Result<Box<dyn UsbDevice>> {
        if self.fail_open {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "假总线:打开被拒",
            ));
        }
        if (vid, pid) == (XINPUT_VID, XINPUT_PID) && self.xinput.load(Ordering::Relaxed) {
            self.log.record("open");
            return Ok(Box::new(FakeUsbDevice {
                log: Arc::clone(&self.log),
            }));
        }
        Err(io::Error::new(
            io::ErrorKind::NotFound,
            "假总线:该 VID:PID 不在位",
        ))
    }
}

/// `mode` 无参:手柄在 DInput(04b4:2412)——显示本套件全功能模式。
#[test]
fn mode_show_reports_dinput_as_full_featured() {
    let bus = FakeBus::new();
    bus.dinput.store(true, Ordering::Relaxed);

    let output = run_mode_show(&*bus);

    assert!(
        output.contains("DInput") && output.contains("04b4:2412"),
        "输出必须点名 DInput 与 VID:PID:\n{output}"
    );
    assert!(
        output.contains("本套件全功能"),
        "DInput 的人话语义 = 本套件全功能:\n{output}"
    );
}

/// `mode` 无参:手柄在 XInput(045e:028e)——通用 Xbox 手柄语义 +
/// 本机切回提示(这是"他机不可见"场景的反向出口)。
#[test]
fn mode_show_reports_xinput_as_generic_xbox_pad() {
    let bus = FakeBus::new();
    bus.xinput.store(true, Ordering::Relaxed);

    let output = run_mode_show(&*bus);

    assert!(
        output.contains("XInput") && output.contains("045e:028e"),
        "输出必须点名 XInput 与 VID:PID:\n{output}"
    );
    assert!(
        output.contains("Xbox") && output.contains("即插即用"),
        "XInput 的人话语义 = 通用 Xbox 手柄、他机即插即用:\n{output}"
    );
    assert!(
        output.contains("mode dinput"),
        "必须给出本机切回全功能的命令:\n{output}"
    );
}

/// `mode` 无参:两种 VID:PID 都不在总线——不在位人话(不报错、不堆栈)。
#[test]
fn mode_show_reports_absent_when_no_vid_pid_matches() {
    let bus = FakeBus::new();

    let output = run_mode_show(&*bus);

    assert!(
        output.contains("不在位") && output.contains("USB"),
        "不在位要说人话并提示检查连接:\n{output}"
    );
}

// ---------------------------------------------------------------------------
// mode xinput:DInput 命令通道 05 ED(fire-and-forget)
// ---------------------------------------------------------------------------

/// `mode xinput`:必须发出一条 `05 ED` 零填充 12 字节命令帧(协议
/// 金样本,CMD_SWITCH_MODE=237),且**不等应答**(send 路径——0xED
/// 不在回显集合)。
#[test]
fn mode_xinput_sends_the_05_ed_switch_frame_and_tells_about_reenumeration() {
    let mut fake = FakeTransport::new();
    // 不注入任何应答:写路径 fire-and-forget,照样必须成功
    let output = run_mode_xinput(&mut fake).expect("05 ED 发送必须成功");

    assert_eq!(
        fake.sent(),
        [vec![0x05, 0xED, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]],
        "出帧必须是 05 ED 零填充 12 字节(协议金样本)"
    );
    assert!(
        output.contains("重新枚举") && output.contains("Xbox 360 手柄"),
        "提示必须说明手柄将重枚举为 Xbox 360 手柄:\n{output}"
    );
    assert!(
        output.contains("lfd-stationctl mode dinput"),
        "提示必须给出本机切回命令:\n{output}"
    );
}

/// `mode xinput` 前置探测:手柄已是 XInput——不必申请属主、不发帧,
/// 一句"无需切换"人话(Ok 提示,非错误)。
#[test]
fn mode_xinput_precheck_says_noop_when_already_xinput() {
    let bus = FakeBus::new();
    bus.xinput.store(true, Ordering::Relaxed);

    match xinput_precheck(&*bus) {
        Ok(Some(note)) => assert!(
            note.contains("已是 XInput") && note.contains("无需切换"),
            "已是 XInput 的人话提示:\n{note}"
        ),
        other => panic!("已是 XInput 应返回 Ok(Some(提示)),实际 {other:?}"),
    }
}

/// `mode xinput` 前置探测:手柄不在位——人话错误,不碰命令通道。
#[test]
fn mode_xinput_precheck_errors_when_pad_absent() {
    let bus = FakeBus::new();

    let err = xinput_precheck(&*bus).expect_err("不在位必须报人话错误");
    assert!(
        err.contains("不在位") && err.contains("USB"),
        "不在位错误要人话并提示查连接:\n{err}"
    );
}

// ---------------------------------------------------------------------------
// mode dinput:usbfs A5 17(open → detach xpad → claim → 写一帧)
// ---------------------------------------------------------------------------

/// `mode dinput`:XInput 在位时,usbfs 调用序必须是
/// open → detach → claim → write,写出唯一一帧 `A5 17` 零填充 15 字节
/// (协议金样本,crc = A5+17 = BC),不等应答、不阻塞等回归。
#[test]
fn mode_dinput_sends_single_a5_17_frame_via_usbfs_takeover() {
    let bus = FakeBus::new();
    bus.xinput.store(true, Ordering::Relaxed);

    let output = run_mode_dinput(&*bus, None).expect("假总线上切换必须成功");

    assert_eq!(
        bus.calls(),
        ["open", "detach", "claim", "write"],
        "usbfs 调用序:open → detach xpad → claim interface 0 → 写一帧"
    );
    assert_eq!(
        bus.writes(),
        [vec![
            0xA5, 0x17, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, // 零填充 args
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, //
            0xBC, // crc = sum(bytes[0..13]) & 0xFF
        ]],
        "出帧必须是 A5 17 零填充 15 字节(协议金样本)"
    );
    assert!(
        output.contains("已发送切换") && output.contains("重枚举") && output.contains("自动接管"),
        "提示:已发送切换、手柄将重枚举、守护进程自动接管:\n{output}"
    );
}

/// `mode dinput` 前置分支:手柄已是 DInput——幂等提示"无需切换",
/// 不碰 usbfs(调用记录为空,一帧不发)。
#[test]
fn mode_dinput_is_a_noop_when_already_dinput() {
    let bus = FakeBus::new();
    bus.dinput.store(true, Ordering::Relaxed);

    let output = run_mode_dinput(&*bus, None).expect("已是 DInput 是幂等成功,不是错误");

    assert!(
        output.contains("已是 DInput") && output.contains("无需切换"),
        "已是 DInput 的人话提示:\n{output}"
    );
    assert!(
        bus.calls().is_empty() && bus.writes().is_empty(),
        "幂等分支不得碰 usbfs、不得发帧(实际 {:?})",
        bus.calls()
    );
}

/// `mode dinput` 前置分支:手柄不在位——人话错误,不碰 usbfs。
#[test]
fn mode_dinput_errors_in_plain_language_when_pad_absent() {
    let bus = FakeBus::new();

    let err = run_mode_dinput(&*bus, None).expect_err("不在位必须报人话错误");

    assert!(
        err.to_string().contains("不在位") && err.to_string().contains("USB"),
        "不在位错误要人话并提示查连接:\n{err}"
    );
    assert!(
        bus.calls().is_empty(),
        "不在位分支不得碰 usbfs(实际 {:?})",
        bus.calls()
    );
}

/// `mode dinput --wait`:DInput 在轮询中途回归(第 2 次探测起出现)——
/// 输出确认回归;帧仍只发一条(等待只是探测,不重发)。
#[test]
fn mode_dinput_wait_confirms_when_dinput_returns_mid_polling() {
    let bus = FakeBus::new();
    bus.xinput.store(true, Ordering::Relaxed);
    // 重枚举脚本:第 2 次 present(DINPUT) 起才在位
    bus.dinput_from_present_call.store(2, Ordering::Relaxed);

    let output = run_mode_dinput(
        &*bus,
        Some(ModeWait {
            polls: 5,
            poll_interval: Duration::ZERO,
        }),
    )
    .expect("等待成功必须 Ok");

    assert!(
        output.contains("已确认手柄回归 DInput"),
        "等待等到回归要如实确认:\n{output}"
    );
    assert_eq!(bus.writes().len(), 1, "等待是纯探测,A5 17 只发一条");
}

/// `mode dinput --wait`:期限内始终不见 04b4:2412——不报错、不阻塞
/// 卡死,如实说明守护进程会在出现时自动接管。
#[test]
fn mode_dinput_wait_reports_honestly_when_dinput_never_returns() {
    let bus = FakeBus::new();
    bus.xinput.store(true, Ordering::Relaxed);
    bus.dinput.store(false, Ordering::Relaxed);

    let output = run_mode_dinput(
        &*bus,
        Some(ModeWait {
            polls: 3,
            poll_interval: Duration::ZERO,
        }),
    )
    .expect("等不到回归也不是错误(切换帧已发出)");

    assert!(
        output.contains("未见 04b4:2412 回归") && output.contains("自动接管"),
        "超时要如实说明并交代自动接管:\n{output}"
    );
}

// ---------------------------------------------------------------------------
// 参数解析与帮助文本
// ---------------------------------------------------------------------------

/// `mode dinput` 参数:无参 = 不等待;`--wait <秒>` = 等回归;其余人话拒绝。
#[test]
fn dinput_args_parse_wait_seconds() {
    use lfd_stationctl::mode::parse_mode_dinput_args;

    assert_eq!(parse_mode_dinput_args(&[]), Ok(None));
    let five = "5".to_string();
    let flag = "--wait".to_string();
    assert_eq!(
        parse_mode_dinput_args(&[flag.clone(), five.clone()]),
        Ok(Some(5))
    );

    for bad in [
        vec![flag.clone()],                                               // --wait 缺秒数
        vec![flag, "x".to_string()],                                      // 秒数不是数字
        vec!["5".to_string()],                                            // 不收位置参数
        vec!["--wait".to_string(), "5".to_string(), "extra".to_string()], // 多余参数
    ] {
        assert!(
            parse_mode_dinput_args(&bad).is_err(),
            "参数不对必须人话拒绝(实际 {bad:?})"
        );
    }
}

/// `mode --help`:双模式语义、他机可见性、与砖路无关都要说清。
#[test]
fn mode_usage_documents_both_modes_visibility_and_no_brick_path() {
    let usage = mode_usage();

    for expected in [
        "xinput",
        "dinput",
        "Xbox 360", // XInput = 通用 Xbox 手柄
        "即插即用", // 他机可见性:XInput 他机即插即用
        "他机",     // DInput 他机不可见的根源要说破
        "砖路",     // 模式切换不是屏幕上传,无砖路
    ] {
        assert!(usage.contains(expected), "帮助缺少 {expected:?}:\n{usage}");
    }
    assert!(
        usage.contains("--wait"),
        "帮助要给出 --wait 可选参数:\n{usage}"
    );
}
