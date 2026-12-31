//! LCD 上传编排接缝(M4-4 工单 03):状态机在假件世界里的行为测试。
//!
//! 边界全假:DInput 命令通道用 `FakeTransport`(记录 05 系出帧),usbfs
//! 用内嵌的固件模型假件(按 §6 语义对 A5 D0/D1/D2/D3 逐帧应答、可注入
//! ret=1 重发/中途失联/A5 17 切回)。断言三件事:
//!
//! 1. **序列**:05 ED → 等 045e:028e → detach/claim → 逐帧
//!    start/985×data/end → EndAll(以 D2 应答)→ A5 17 → 等 04b4:2412;
//! 2. **退回**:上传异常尽力发 A5 17 切回 DInput,超时置"需要拔插";
//! 3. **砖路禁令**(守卫):任何路径的出帧里都不得出现 DInput 版屏幕
//!    start(`05 A5 D0 …`,协议 §6:进了上传模式固件 NAK 一切 HID OUT,
//!    恢复=拔电)。
//!
//! **绝不向真设备发任何屏幕上传命令**——测试全部走假件。

use std::collections::VecDeque;
use std::io;
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use lfd_station_protocol::command::{CMD_SWITCH_MODE, COMMAND_FRAME_LEN};
use lfd_station_protocol::xinput_screen::{
    SCREEN_CMD_DATA, SCREEN_CMD_END, SCREEN_CMD_END_ALL, SCREEN_CMD_START,
};
use lfd_station_screen::{Animation, FRAME_LEN};
use lfd_stationd::lcd_upload::{
    LcdUploadError, ThreadedUploadLauncher, UploadCell, UploadConfig, UploadLauncher, UploadPhase,
    run_upload,
};
use lfd_stationd::shared_device::SharedVendor;
use lfd_stationd::transport::{CommandTransport, FakeTransport};
use lfd_stationd::usbfs::{DINPUT_PID, DINPUT_VID, UsbDevice, UsbFs, XINPUT_PID, XINPUT_VID};

// ---------------------------------------------------------------------------
// 固件模型假件:按 §6 语义应答,按需注入故障
// ---------------------------------------------------------------------------

/// 把一条 screen 应答包进 64B Xbox 输入报文(§2:vendor payload 偏移 14,
/// `r[14]=5A r[15]=A5`,cmd=r[16]、ret=r[18]、size/offset=r[19..20] 大端)。
fn screen_reply_report(cmd: u8, ret: u8, size_or_offset: u16) -> Vec<u8> {
    let mut report = vec![0u8; 64];
    report[14] = 0x5A;
    report[15] = 0xA5;
    report[16] = cmd;
    report[18] = ret;
    report[19..21].copy_from_slice(&size_or_offset.to_be_bytes());
    report
}

/// 全黑单帧(头 `04 80 02 0A` + 零像素;即 convert() 对全黑 160×80 图的
/// 输出形态)。数据内容确定,金样本可手算。
fn black_frame() -> [u8; FRAME_LEN] {
    let mut frame = [0u8; FRAME_LEN];
    frame[..4].copy_from_slice(&[0x04, 0x80, 0x02, 0x0A]);
    frame
}

fn one_frame_animation() -> Animation {
    Animation {
        frames: vec![black_frame()],
        delays_ms: vec![0],
    }
}

/// 假固件:记录全部 OUT 帧、按 §6 语义生成应答;故障注入旋钮:
/// `resend_once_offset`/`resend_forever_offset`(数据包 offset:先吃一次
/// ret=1 / 永远 ret=1)、`dead_from_write`/`silent_from_write`(第 k 次
/// 写起失联)、`chatter`(ep1 持续推无关输入报文、应答永不出现——
/// 2026-11-04 实机首测 packet 0 挂起的形态,工单 03 W2)。
struct Firmware {
    writes: Mutex<Vec<Vec<u8>>>,
    pending: Mutex<VecDeque<Vec<u8>>>,
    detach_count: AtomicU32,
    claim_count: AtomicU32,
    resend_once_offset: AtomicU16, // 0xFFFF = 不注入;命中 offset 首次 ret=1
    resend_once_fired: AtomicBool,
    resend_forever_offset: AtomicU16,
    dead_from_write: AtomicU32, // 0 = 不注入;k = 第 k 次写起报设备消失
    silent_from_write: AtomicU32,
    chatter: AtomicBool, // true = read 只回 64B 全零输入报文(r[14..16] 无标签)
    duplicate_echoes: AtomicBool, // true = 模拟 Apex 4 固件对 D0/D1/D2 连续回双倍相同应答
    end_all_cmd_d3: AtomicBool, // true = EndAll 回 D3 而非 D2
    timeout_once_offset: AtomicU16, // 命中 offset 首次静默超时,重发后放行
    timeout_once_fired: AtomicBool,
    switch_back_seen: AtomicBool,
}

impl Firmware {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            writes: Mutex::new(Vec::new()),
            pending: Mutex::new(VecDeque::new()),
            detach_count: AtomicU32::new(0),
            claim_count: AtomicU32::new(0),
            resend_once_offset: AtomicU16::new(u16::MAX),
            resend_once_fired: AtomicBool::new(false),
            resend_forever_offset: AtomicU16::new(u16::MAX),
            dead_from_write: AtomicU32::new(0),
            silent_from_write: AtomicU32::new(0),
            chatter: AtomicBool::new(false),
            duplicate_echoes: AtomicBool::new(false),
            end_all_cmd_d3: AtomicBool::new(false),
            timeout_once_offset: AtomicU16::new(u16::MAX),
            timeout_once_fired: AtomicBool::new(false),
            switch_back_seen: AtomicBool::new(false),
        })
    }

    fn sent(&self) -> Vec<Vec<u8>> {
        self.writes.lock().unwrap().clone()
    }

    fn on_write(&self, data: &[u8]) -> io::Result<()> {
        let ordinal = {
            let mut writes = self.writes.lock().unwrap();
            writes.push(data.to_vec());
            writes.len() as u32 // 1-based 本次写序号
        };
        let dead_from = self.dead_from_write.load(Ordering::Relaxed);
        if dead_from != 0 && ordinal >= dead_from {
            return Err(io::Error::new(
                io::ErrorKind::NotConnected,
                "假固件:设备已消失(拔出/重枚举)",
            ));
        }
        if data.len() >= 2 && data[0] == 0xA5 && data[1] == 0x17 {
            self.switch_back_seen.store(true, Ordering::Relaxed);
            return Ok(()); // A5 17 触发重枚举,无应答
        }
        let silent_from = self.silent_from_write.load(Ordering::Relaxed);
        if silent_from != 0 && ordinal >= silent_from {
            return Ok(()); // 命令收下,但从此不应答(read_urb 超时)
        }
        if data.len() < 2 || data[0] != 0xA5 {
            return Ok(());
        }
        let mut pending = self.pending.lock().unwrap();
        let dup = self.duplicate_echoes.load(Ordering::Relaxed);
        match data[1] {
            SCREEN_CMD_START => {
                let size = u16::from_be_bytes([data[8], data[9]]);
                pending.push_back(screen_reply_report(SCREEN_CMD_START, 0, size));
                if dup {
                    pending.push_back(screen_reply_report(SCREEN_CMD_START, 0, size));
                }
            }
            SCREEN_CMD_DATA => {
                let offset = u16::from_be_bytes([data[2], data[3]]);
                let timeout_once = self.timeout_once_offset.load(Ordering::Relaxed);
                let timeout_fired = self.timeout_once_fired.load(Ordering::Relaxed);
                if offset == timeout_once && !timeout_fired {
                    self.timeout_once_fired.store(true, Ordering::Relaxed);
                    return Ok(()); // 模拟丢包:本次无应答,等调用方超时重发
                }
                let once = self.resend_once_offset.load(Ordering::Relaxed);
                let fired = self.resend_once_fired.load(Ordering::Relaxed);
                let forever = self.resend_forever_offset.load(Ordering::Relaxed);
                if offset == forever || (offset == once && !fired) {
                    // ret=1:要求重发同一包(once 语义:重发一次后放行)
                    if offset == once {
                        self.resend_once_fired.store(true, Ordering::Relaxed);
                    }
                    pending.push_back(screen_reply_report(SCREEN_CMD_DATA, 1, offset));
                } else {
                    pending.push_back(screen_reply_report(SCREEN_CMD_DATA, 0, offset));
                    if dup {
                        pending.push_back(screen_reply_report(SCREEN_CMD_DATA, 0, offset));
                    }
                }
            }
            SCREEN_CMD_END => {
                pending.push_back(screen_reply_report(SCREEN_CMD_END, 0, 0));
                if dup {
                    pending.push_back(screen_reply_report(SCREEN_CMD_END, 0, 0));
                }
            }
            SCREEN_CMD_END_ALL => {
                let reply_cmd = if self.end_all_cmd_d3.load(Ordering::Relaxed) {
                    SCREEN_CMD_END_ALL
                } else {
                    // §6 quirk:固件通常以 **D2** 应答 EndAll
                    SCREEN_CMD_END
                };
                pending.push_back(screen_reply_report(reply_cmd, 0, 0));
            }
            _ => {}
        }
        Ok(())
    }

    fn read(&self) -> io::Result<Vec<u8>> {
        let writes = self.writes.lock().unwrap().len() as u32;
        let silent_from = self.silent_from_write.load(Ordering::Relaxed);
        if silent_from != 0 && writes >= silent_from {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "假固件:静默(不应答)",
            ));
        }
        if self.chatter.load(Ordering::Relaxed) {
            // 无关输入报文:64B 全零(r[14..16] 无 5A A5 标签,parse 不认)
            return Ok(vec![0u8; 64]);
        }
        self.pending
            .lock()
            .unwrap()
            .pop_front()
            .ok_or_else(|| io::Error::new(io::ErrorKind::TimedOut, "假固件:静默(无应答)"))
    }
}

/// 假 usbfs 设备:固件模型的一个句柄。
struct FakeUsbDevice {
    firmware: Arc<Firmware>,
}

impl UsbDevice for FakeUsbDevice {
    fn detach_kernel_driver(&mut self) -> io::Result<()> {
        self.firmware.detach_count.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
    fn claim_interface(&mut self) -> io::Result<()> {
        self.firmware.claim_count.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
    fn write_urb(&mut self, data: &[u8]) -> io::Result<()> {
        self.firmware.on_write(data)
    }
    fn read_urb(&mut self, _timeout: Duration) -> io::Result<Vec<u8>> {
        self.firmware.read()
    }
}

/// 假 usbfs 总线:XInput 出现时机与 DInput 回归可脚本化。
struct FakeBus {
    firmware: Arc<Firmware>,
    xinput_present_from_call: AtomicU32, // 第 k 次 present(XINPUT) 起为真
    dinput_returns: AtomicBool,          // A5 17 后 DInput 是否回归
    present_log: Mutex<Vec<(u16, u16)>>,
}

impl FakeBus {
    fn with(firmware: Arc<Firmware>) -> Arc<Self> {
        Arc::new(Self {
            firmware,
            xinput_present_from_call: AtomicU32::new(1),
            dinput_returns: AtomicBool::new(true),
            present_log: Mutex::new(Vec::new()),
        })
    }
}

impl UsbFs for FakeBus {
    fn present(&self, vid: u16, pid: u16) -> bool {
        let ordinal = {
            let mut log = self.present_log.lock().unwrap();
            log.push((vid, pid));
            log.iter().filter(|(v, p)| *v == vid && *p == pid).count() as u32
        };
        if vid == XINPUT_VID && pid == XINPUT_PID {
            return ordinal >= self.xinput_present_from_call.load(Ordering::Relaxed);
        }
        if vid == DINPUT_VID && pid == DINPUT_PID {
            return self.firmware.switch_back_seen.load(Ordering::Relaxed)
                && self.dinput_returns.load(Ordering::Relaxed);
        }
        false
    }

    fn open(&self, vid: u16, pid: u16) -> io::Result<Box<dyn UsbDevice>> {
        if vid == XINPUT_VID && pid == XINPUT_PID {
            return Ok(Box::new(FakeUsbDevice {
                firmware: Arc::clone(&self.firmware),
            }));
        }
        Err(io::Error::new(
            io::ErrorKind::NotFound,
            "假总线:只有 XInput 可开",
        ))
    }
}

// ---------------------------------------------------------------------------
// 世界:一次上传运行的全部可观察产物
// ---------------------------------------------------------------------------

struct Outcome {
    result: Result<(), LcdUploadError>,
    dinput_frames: Vec<Vec<u8>>,
    usb_frames: Vec<Vec<u8>>,
    firmware: Arc<Firmware>,
    progress: Arc<UploadCell>,
}

fn config() -> UploadConfig {
    UploadConfig {
        poll_interval: Duration::ZERO,
        xinput_wait_polls: 50,
        dinput_wait_polls: 50,
        reply_timeout: Duration::from_millis(10),
        end_reply_timeout: Duration::from_millis(20),
        post_end_all_delay: Duration::ZERO,
        timeout_retries: 0,
        drain_before_end_all: true,
        resend_limit: 32,
    }
}

fn run(anim: &Animation) -> Outcome {
    run_with(anim, &config(), |_, _, _, _| {})
}

/// 带假件定制旋钮跑一次上传(firmware、bus、transport、进度宿主在
/// 建好后、运行前交给闭包注入故障/取消)。
fn run_with(
    anim: &Animation,
    config: &UploadConfig,
    tune: impl FnOnce(Arc<Firmware>, Arc<FakeBus>, &mut FakeTransport, &Arc<UploadCell>),
) -> Outcome {
    let firmware = Firmware::new();
    let bus = FakeBus::with(Arc::clone(&firmware));
    let mut dinput = FakeTransport::new();
    let progress = UploadCell::new();
    tune(
        Arc::clone(&firmware),
        Arc::clone(&bus),
        &mut dinput,
        &progress,
    );

    let result = run_upload(|frame| dinput.send(frame), &*bus, anim, config, &progress);
    Outcome {
        result,
        dinput_frames: dinput.sent().to_vec(),
        usb_frames: firmware.sent(),
        firmware,
        progress,
    }
}

/// 砖路禁令的单一判据:DInput 版屏幕 start = `05 A5 D0 …`(§6:该命令
/// 会被应答并使固件进入上传模式,随后 NAK 一切 HID OUT,恢复=拔电)。
/// 两条通道的**全部**出帧都不得命中这一字节形态。
fn assert_no_dinput_screen_start(scope: &str, frames: &[Vec<u8>]) {
    for frame in frames {
        let brick = frame.len() >= 3
            && frame[0] == 0x05
            && frame[1] == 0xA5
            && frame[2] == SCREEN_CMD_START;
        assert!(
            !brick,
            "{scope}:出现 DInput 版屏幕 start(砖路禁令违反):{:02x?}",
            &frame[..frame.len().min(12)]
        );
    }
}

/// 守卫:对已知全部代码路径(成功、重发、失联退回)执行禁令扫描。
fn assert_brick_ban_on_all_paths(outcomes: &[(&str, &Outcome)]) {
    for (scope, outcome) in outcomes {
        assert_no_dinput_screen_start(scope, &outcome.dinput_frames);
        assert_no_dinput_screen_start(scope, &outcome.usb_frames);
        // 顺带钉死通道形状:usbfs 出帧都是 A5 系(XInput 命令帧),
        // DInput 出帧都是 05 系(12 字节命令帧)
        for frame in &outcome.usb_frames {
            assert_eq!(frame[0], 0xA5, "{scope}:usbfs 只发 XInput A5 系帧");
        }
        for frame in &outcome.dinput_frames {
            assert_eq!(frame[0], 0x05, "{scope}:DInput 通道只发 05 系帧");
            assert_eq!(frame.len(), COMMAND_FRAME_LEN);
        }
    }
}

// ---------------------------------------------------------------------------
// 全序列:1 帧动画的快乐路径
// ---------------------------------------------------------------------------

/// 1 帧 = 985 包(25 604 = 984×26 + 20,末包 FF 填充)。usbfs 侧总写数 =
/// 1 start + 985 data + 1 end + 1 EndAll + 1 A5 17 = 989;DInput 侧只发
/// 一条 `05 ED`(fire-and-forget,0xED 不在回显集合)。
#[test]
fn one_frame_upload_runs_the_full_documented_sequence() {
    let outcome = run(&one_frame_animation());

    // DInput 侧:仅一条 05 ED
    assert_eq!(
        outcome.dinput_frames,
        vec![{
            let mut f = vec![0u8; COMMAND_FRAME_LEN];
            f[0] = 0x05;
            f[1] = CMD_SWITCH_MODE;
            f
        }],
        "DInput 通道只发模式切换命令 05 ED"
    );

    let usb = outcome.usb_frames;
    assert_eq!(usb.len(), 989, "1+985+1+1+1 = 989 次 URB 写");

    // start(gifType=1、N=1、num=1、period=02、size=0x6404;
    // crc 手算(sum(bytes 1..9,不含 A5):D0+09+01+01+01+01+02+64+04
    // = 327 → 0x47)
    assert_eq!(
        usb[0],
        vec![
            0xA5, 0xD0, 0x09, 0x01, 0x01, 0x01, 0x01, 0x02, 0x64, 0x04, 0x47, 0x00, 0x00, 0x00,
            0x00
        ],
        "start 帧逐字节(§6 布局,crc 不含 A5)"
    );

    // 第 1 包 data:A5 D1 0000 + 帧头 04 80 02 0A + 22 字节零像素;
    // crc 手算 = 0x61(与协议金样本 data_frame_encodes_full_chunk 同款)
    assert_eq!(usb[1][..5], [0xA5, 0xD1, 0x00, 0x00, 0x04][..]);
    assert_eq!(usb[1][5..8], [0x80, 0x02, 0x0A][..]);
    assert_eq!(usb[1][8..30], [0x00u8; 22][..]);
    assert_eq!(usb[1][30], 0x61);

    // 末包 data(offset 984×26 = 0x63F0):20 字节零 + 6×FF 填充;
    // crc 手算:D1+63+F0+20×00+6×FF = 209+99+240+1530 = 2078 → 0x1E
    let last_data = &usb[985];
    assert_eq!(last_data[0..2], [0xA5, 0xD1]);
    assert_eq!(last_data[2..4], [0x63, 0xF0][..], "末包 offset = 25584");
    assert_eq!(last_data[4..24], [0x00u8; 20][..]);
    assert_eq!(last_data[24..30], [0xFFu8; 6][..]);
    assert_eq!(last_data[30], 0x1E);

    // 985 个 data 包的 offset 严格 0,26,…,25584(每包恰好一次)
    let offsets: Vec<u16> = usb[1..986]
        .iter()
        .map(|f| u16::from_be_bytes([f[2], f[3]]))
        .collect();
    let expected: Vec<u16> = (0..985u32).map(|k| (k * 26) as u16).collect();
    assert_eq!(offsets, expected, "逐包 offset 顺序推进、无跳无重");

    // end(num=1、sent=0x6404;crc 手算(sum bytes 1..7,含 byte7 的 00):
    // D2+07+01+01+64+04+00 = 323 → 0x43)
    assert_eq!(
        usb[986],
        vec![
            0xA5, 0xD2, 0x07, 0x01, 0x01, 0x64, 0x04, 0x00, 0x43, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00
        ]
    );

    // EndAll(N=1;固件以 D2 应答——quirk 在假件里;crc 手算:
    // D3+07+01+01+00+00+00 = 220 → 0xDC)
    assert_eq!(
        usb[987],
        vec![
            0xA5, 0xD3, 0x07, 0x01, 0x01, 0x00, 0x00, 0x00, 0xDC, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00
        ]
    );

    // A5 17 切回(crc = A5+17 = 0xBC,含头)
    assert_eq!(
        usb[988],
        vec![
            0xA5, 0x17, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xBC //
        ]
    );

    // 接管顺序:detach 一次、claim 一次(第一笔写发生在接管之后)
    assert_eq!(outcome.firmware.detach_count.load(Ordering::Relaxed), 1);
    assert_eq!(outcome.firmware.claim_count.load(Ordering::Relaxed), 1);

    outcome.result.expect("快乐路径必须成功");
    let snapshot = outcome.progress.snapshot();
    assert_eq!(snapshot.phase, lfd_stationd::lcd_upload::UploadPhase::Done);
    assert_eq!(snapshot.frames_total, 1);
    assert_eq!(snapshot.packets_total, 985);
    assert_eq!(snapshot.frame, 1);
    assert_eq!(snapshot.packet, 985);
    assert_eq!(snapshot.error, None);
}

/// 砖路禁令(工单守卫测试):已测的全部代码路径(成功、ret=1 重发、
/// 无限重发中止;后续失败分支追加)上,两条通道的全部出帧都不得出现
/// `05 A5 D0` 形态。
#[test]
fn dinput_screen_start_is_never_constructed_on_any_tested_path() {
    let happy = run(&one_frame_animation());
    let resend = run_with(&one_frame_animation(), &config(), |fw, _, _, _| {
        fw.resend_once_offset.store(26 * 7, Ordering::Relaxed);
    });
    let mut low_limit = config();
    low_limit.resend_limit = 3;
    let endless = run_with(&one_frame_animation(), &low_limit, |fw, _, _, _| {
        fw.resend_forever_offset.store(26 * 100, Ordering::Relaxed);
    });
    let silent = run_with(&one_frame_animation(), &config(), |fw, _, _, _| {
        fw.silent_from_write.store(5, Ordering::Relaxed);
    });
    let dead = run_with(&one_frame_animation(), &config(), |fw, _, _, _| {
        fw.dead_from_write.store(900, Ordering::Relaxed);
    });
    let mut no_return = config();
    no_return.resend_limit = 3;
    let switchback_fail = run_with(&one_frame_animation(), &no_return, |_fw, bus, _, _| {
        bus.dinput_returns.store(false, Ordering::Relaxed);
    });
    assert_brick_ban_on_all_paths(&[
        ("快乐路径", &happy),
        ("ret=1 重发", &resend),
        ("无限重发中止", &endless),
        ("中途静默退回", &silent),
        ("中途失联需拔插", &dead),
        ("EndAll 后切回失败", &switchback_fail),
    ]);
}

// ---------------------------------------------------------------------------
// ret=1 重发:同一包原样重写,序列不乱
// ---------------------------------------------------------------------------

/// 固件对第 8 包(offset 182)首次应答 ret=1:编排必须原样重发同一包
/// (同一 offset 写两次、字节逐位一致),随后按 ok 继续,总数 989+1。
#[test]
fn ret1_reply_resends_the_identical_packet_then_proceeds() {
    let outcome = run_with(&one_frame_animation(), &config(), |fw, _bus, _t, _| {
        fw.resend_once_offset.store(26 * 7, Ordering::Relaxed);
    });
    let usb = outcome.usb_frames;
    assert_eq!(usb.len(), 990, "989 + 1 次重发");

    let at_offset: Vec<&Vec<u8>> = usb
        .iter()
        .filter(|f| f[1] == SCREEN_CMD_DATA && u16::from_be_bytes([f[2], f[3]]) == 26 * 7)
        .collect();
    assert_eq!(at_offset.len(), 2, "该包恰好写两次");
    assert_eq!(at_offset[0], at_offset[1], "重发的字节逐位一致(含 crc)");

    // 其余包的 offset 依旧 0,26,…,25584 各一次(重发不乱序、不跳包)
    let mut counts = std::collections::BTreeMap::new();
    for f in usb.iter().filter(|f| f[1] == SCREEN_CMD_DATA) {
        *counts.entry(u16::from_be_bytes([f[2], f[3]])).or_insert(0) += 1;
    }
    assert_eq!(counts.len(), 985);
    assert!(
        counts.values().all(|n| *n == 1 || *n == 2),
        "只有被重发的包写两次"
    );
    assert_eq!(counts[&(26 * 7)], 2);

    outcome.result.expect("一次重发不影响结果");
    assert_eq!(outcome.progress.snapshot().phase, UploadPhase::Done);
}

/// 固件无限要求重发(resend_forever):连续超过 `resend_limit` 次判异常
/// 中止——人话错误点名"重发",并走退回路径(假件里 A5 17 可达 →
/// Failed 而非 NeedsReplug)。
#[test]
fn endless_resend_requests_abort_with_a_friendly_error() {
    let mut cfg = config();
    cfg.resend_limit = 3;
    let outcome = run_with(&one_frame_animation(), &cfg, |fw, _bus, _t, _| {
        fw.resend_forever_offset.store(26 * 100, Ordering::Relaxed);
    });

    let error = outcome.result.expect_err("无限重发必须中止");
    assert!(
        error.message.contains("重发"),
        "错误点名重发:{}",
        error.message
    );
    assert!(!error.needs_replug, "A5 17 通道在,能退回");
    let snapshot = outcome.progress.snapshot();
    assert_eq!(snapshot.phase, UploadPhase::Failed);
    assert!(snapshot.error.as_deref().unwrap_or("").contains("重发"));

    // 退回:写序列的最后一帧是 A5 17
    let usb = outcome.usb_frames;
    assert_eq!(usb.last().unwrap()[..2], [0xA5, 0x17]);
}

// ---------------------------------------------------------------------------
// 中途失败退回:尽力 A5 17 → 等 DInput;超时置"需要拔插"
// ---------------------------------------------------------------------------

/// 设备第 4 包起静默(命令收下、不应答):编排报人话错误并尽力退回——
/// A5 17 仍可达,假件里 DInput 随之回归,状态 = Failed(可直接重试),
/// 不需要拔插。
#[test]
fn silent_device_mid_upload_recovers_back_to_dinput() {
    let outcome = run_with(&one_frame_animation(), &config(), |fw, _bus, _t, _| {
        fw.silent_from_write.store(5, Ordering::Relaxed); // start+3 包之后
    });

    let error = outcome.result.expect_err("静默必须失败");
    assert!(
        error.message.contains("数据包 4") && error.message.contains("无应答"),
        "错误定位到包号:{message}",
        message = error.message
    );
    assert!(!error.needs_replug, "退回成功,无需拔插");
    assert!(
        error.message.contains("已自动切回 DInput"),
        "文案明说已退回:{message}",
        message = error.message
    );

    // 写序列:正常部分 + 失败的那包 + A5 17 收尾
    let usb = &outcome.usb_frames;
    assert_eq!(usb.last().unwrap()[..2], [0xA5, 0x17], "最后一笔是 A5 17");

    let snapshot = outcome.progress.snapshot();
    assert_eq!(snapshot.phase, UploadPhase::Failed);
    assert_eq!(snapshot.frame, 1);
    assert_eq!(snapshot.packet, 3, "进度停在最后送达的包");
    assert!(
        snapshot.error.as_deref().unwrap_or("").contains("数据包 4"),
        "进度错误同源"
    );
}

/// 设备直接消失(写报错):A5 17 也发不出去,DInput 不会回归 → 状态 =
/// NeedsReplug,文案明说"拔插",且说明重新插拔即可恢复(非断电救砖)。
#[test]
fn dead_device_mid_upload_reports_needs_replug() {
    let outcome = run_with(&one_frame_animation(), &config(), |fw, _bus, _t, _| {
        fw.dead_from_write.store(900, Ordering::Relaxed);
    });

    let error = outcome.result.expect_err("设备消失必须失败");
    assert!(error.needs_replug, "退回失败 → 需要拔插");
    assert!(
        error.message.contains("拔插"),
        "文案要求拔插:{message}",
        message = error.message
    );
    assert_eq!(outcome.progress.snapshot().phase, UploadPhase::NeedsReplug);
}

/// 全部帧 + EndAll 已成功,但 A5 17 之后 DInput 不回归(切回失败):
/// 内容已上传,状态 = NeedsReplug,文案明说"上传已完成/已保存"。
#[test]
fn switchback_failure_after_endall_keeps_needs_replug_with_saved_hint() {
    let outcome = run_with(&one_frame_animation(), &config(), |fw, bus, _t, _| {
        let _ = fw;
        bus.dinput_returns.store(false, Ordering::Relaxed);
    });

    let error = outcome.result.expect_err("DInput 不回归必须报错");
    assert!(error.needs_replug);
    assert!(
        error.message.contains("上传已完成"),
        "文案点明内容已保存:{message}",
        message = error.message
    );
    // 全序列照常走完(989 写),只是回程确认失败
    assert_eq!(outcome.usb_frames.len(), 989);
    assert_eq!(outcome.progress.snapshot().phase, UploadPhase::NeedsReplug);
}

// ---------------------------------------------------------------------------
// 准备段:05 ED 发出但 XInput 不出现 / 空动画前置拒绝
// ---------------------------------------------------------------------------

/// `05 ED` 已发,但 `045e:028e` 一直不出现:等待轮数用尽报人话错误
/// (点名 045e:028e,提示手柄应仍在 DInput、可重试);不碰 usbfs、
/// 不需要拔插。此时 DInput 会话还在,无需退回。
#[test]
fn xinput_never_enumerating_times_out_with_a_friendly_error() {
    let outcome = run_with(&one_frame_animation(), &config(), |_fw, bus, _t, _| {
        bus.xinput_present_from_call
            .store(u32::MAX, Ordering::Relaxed); // 永不出现
    });

    let error = outcome.result.expect_err("等不到 XInput 必须失败");
    assert!(
        error.message.contains("045e:028e"),
        "错误点名 VID:PID:{message}",
        message = error.message
    );
    assert!(
        error.message.contains("未进入上传模式"),
        "人话说清发生了什么:{message}",
        message = error.message
    );
    assert!(!error.needs_replug, "设备仍在 DInput,无需拔插");

    // DInput 通道只发了 05 ED;usbfs 侧一笔未写(open 都没发生)
    assert_eq!(outcome.dinput_frames.len(), 1);
    assert!(
        outcome.usb_frames.is_empty(),
        "XInput 没出现,不得向 usbfs 写任何东西"
    );
    assert_eq!(outcome.progress.snapshot().phase, UploadPhase::Failed);
}

/// 空动画(零帧)与超长动画(>255 帧,start 帧的 N 是单字节)都在发
/// 任何东西之前前置拒绝——协议形态错误,不是设备问题。
#[test]
fn empty_animation_is_rejected_before_touching_any_channel() {
    let empty = Animation {
        frames: vec![],
        delays_ms: vec![],
    };
    let outcome = run(&empty);

    let error = outcome.result.expect_err("空动画必须拒绝");
    assert!(
        error.message.contains("帧"),
        "人话点名帧数问题:{message}",
        message = error.message
    );
    assert!(!error.needs_replug);
    assert!(outcome.dinput_frames.is_empty(), "DInput 通道未发 05 ED");
    assert!(outcome.usb_frames.is_empty());
    assert_eq!(outcome.progress.snapshot().phase, UploadPhase::Failed);

    // >255 帧:start 帧 N 单字节装不下,同样前置拒绝(convert 上游
    // 限 35 帧,这里兜底手搓 Animation 的调用方)
    let too_many = Animation {
        frames: vec![black_frame(); 256],
        delays_ms: vec![0; 256],
    };
    let outcome = run(&too_many);
    assert!(outcome.result.is_err(), "256 帧必须拒绝");
    assert!(outcome.dinput_frames.is_empty());
    assert!(outcome.usb_frames.is_empty());
}

// ---------------------------------------------------------------------------
// 应答总期限(工单 03 W2,2026-11-04 实机首测):packet 0 无限挂起的修复
// ---------------------------------------------------------------------------

/// 真机首测形态:ep1 持续推无关输入报文(64B、r[14..16] 无 5A A5 标签),
/// start 应答永不出现。旧实现的内层读循环每次 read 都拿到数据,单次
/// read 的期限永远不触发,于是无限跳过(>50s 挂在 packet 0)。修复后:
/// 单条命令的应答等待有**总期限**,到点上抛人话错误(点名步骤、指路
/// ep1 抓取开关)并退回,状态如实停在卡住的位置。
#[test]
fn start_reply_drowned_in_input_stream_times_out_with_position() {
    let mut cfg = config();
    cfg.reply_timeout = Duration::from_millis(30);
    let outcome = run_with(&one_frame_animation(), &cfg, |fw, _bus, _transport, _| {
        fw.chatter.store(true, Ordering::Relaxed);
    });

    let error = outcome.result.expect_err("应答被淹没必须按总期限失败");
    assert!(
        error.message.contains("start") && error.message.contains("无应答"),
        "错误点名卡住的步骤:{message}",
        message = error.message
    );
    assert!(
        error.message.contains("LFD_LCD_DUMP_EP1"),
        "错误指路诊断开关:{message}",
        message = error.message
    );
    assert!(!error.needs_replug, "假件里 A5 17 通道在,能退回");

    // 退回:最后一笔写是 A5 17
    assert_eq!(
        outcome.usb_frames.last().unwrap()[..2],
        [0xA5, 0x17],
        "失败后必须尽力切回 DInput"
    );

    // 状态如实停在卡住位置:第 1 帧、0 包送达、卡在 start 步(工单 W2
    // "如实反映到哪一帧哪一包"——step 补齐帧内步骤这半边)
    let snapshot = outcome.progress.snapshot();
    assert_eq!(snapshot.phase, UploadPhase::Failed);
    assert_eq!((snapshot.frame, snapshot.packet), (1, 0));
    assert_eq!(snapshot.step, "start", "卡住的帧内步骤要如实:{snapshot:?}");
}

// ---------------------------------------------------------------------------
// ep1 原始抓取诊断开关(LFD_LCD_DUMP_EP1,工单 03 W2)
// ---------------------------------------------------------------------------

/// 额度内逐条格式化(小写 hex、序号、长度,screen 应答标签一眼可辨),
/// 额度用尽不再产出——供实机对照 §2 框架(r[14]=5A r[15]=A5)。
#[test]
fn ep1_dump_formats_lines_and_respects_the_budget() {
    use lfd_stationd::lcd_upload::Ep1Dump;

    let mut dump = Ep1Dump::with_budget(2);
    let screen_report = screen_reply_report(SCREEN_CMD_START, 0, 0x6404);
    let first = dump.record(&screen_report).expect("第 1 条在额度内");
    assert!(first.contains("#0"), "序号从 0 起:{first}");
    assert!(first.contains("64B"), "报出长度:{first}");
    assert!(first.contains("5a a5"), "hex 小写:{first}");
    assert!(first.contains("<5a a5>"), "screen 应答标签标注:{first}");

    let second = dump.record(&[0u8; 64]).expect("第 2 条在额度内");
    assert!(second.contains("#1"), "序号推进:{second}");
    assert!(!second.contains("<5a a5>"), "普通输入报文不加标注:{second}");

    assert!(
        dump.record(&screen_report).is_none(),
        "额度尽后不再产出(默认 0 = 完全关闭)"
    );
}

/// 环境变量解析:N 合法取 N,缺省/非法/负数一律 0(关闭)。
#[test]
fn ep1_dump_env_budget_parses_or_defaults_to_off() {
    use lfd_stationd::lcd_upload::parse_ep1_dump_budget;

    assert_eq!(parse_ep1_dump_budget(None), 0);
    assert_eq!(parse_ep1_dump_budget(Some("0")), 0);
    assert_eq!(parse_ep1_dump_budget(Some("64")), 64);
    assert_eq!(parse_ep1_dump_budget(Some(" 8 ")), 8, "容忍首尾空白");
    assert_eq!(parse_ep1_dump_budget(Some("abc")), 0, "非法值=关闭");
    assert_eq!(parse_ep1_dump_budget(Some("-1")), 0, "负数=关闭");
    assert_eq!(parse_ep1_dump_budget(Some("")), 0, "空串=关闭");
}

// ---------------------------------------------------------------------------
// 逐包进度如实上报(工单 03 W2):step 字段补齐"帧内当前步骤"
// ---------------------------------------------------------------------------

/// 快乐路径全程走完后,step 保留最后成功的步骤(EndAll);逐包循环
/// 期间 step 为 "data"(packet 字段逐包推进,由快乐路径金样本覆盖)。
#[test]
fn progress_step_tracks_the_in_frame_phase_of_the_upload() {
    let outcome = run(&one_frame_animation());
    outcome.result.expect("快乐路径必须成功");
    let snapshot = outcome.progress.snapshot();
    assert_eq!(
        snapshot.step, "end_all",
        "终态保留最后成功步骤:{snapshot:?}"
    );

    // 逐包推进中途的 step:让上传在第 4 包处失败(silent),终态快照
    // 的 step 停在 data、packet 停在最后送达的 3——帧内位置 + 帧内步骤
    // 两半都如实
    let outcome = run_with(&one_frame_animation(), &config(), |fw, _bus, _t, _| {
        fw.silent_from_write.store(5, Ordering::Relaxed);
    });
    outcome.result.expect_err("静默必须失败");
    let snapshot = outcome.progress.snapshot();
    assert_eq!(snapshot.step, "data", "{snapshot:?}");
    assert_eq!(snapshot.packet, 3, "packet 停在最后送达包:{snapshot:?}");
}

// ---------------------------------------------------------------------------
// lcd_cancel(工单 03 W2):卡死可取消,安全释放/复位上传状态机
// ---------------------------------------------------------------------------

/// 上传卡在应答等待(输入流淹没,总期限 8 s 远未到)时置取消旗标:
/// 等待循环逐条报文检查旗标,立即中止并走既有退回(尽力 A5 17 + 等
/// DInput 回归),终态 Failed、文案点名取消;生效远快于总期限,证明
/// 是取消打断而非超时。
#[test]
fn cancel_mid_wait_aborts_and_recovers_to_dinput() {
    let mut cfg = config();
    cfg.reply_timeout = Duration::from_secs(8);
    let started = std::time::Instant::now();
    let outcome = run_with(
        &one_frame_animation(),
        &cfg,
        |fw, _bus, _transport, cell| {
            fw.chatter.store(true, Ordering::Relaxed);
            let cell = Arc::clone(cell);
            thread::spawn(move || {
                thread::sleep(Duration::from_millis(50));
                cell.request_cancel();
            });
        },
    );

    let error = outcome.result.expect_err("取消必须中止上传");
    assert!(
        error.message.contains("取消"),
        "文案点名取消:{message}",
        message = error.message
    );
    assert!(!error.needs_replug, "A5 17 通道在,能退回");
    assert!(
        started.elapsed() < Duration::from_secs(4),
        "取消要远早于 8s 总期限生效(实际 {:?})",
        started.elapsed()
    );
    assert_eq!(
        outcome.usb_frames.last().unwrap()[..2],
        [0xA5, 0x17],
        "取消后必须尽力切回 DInput"
    );
    let snapshot = outcome.progress.snapshot();
    assert_eq!(snapshot.phase, UploadPhase::Failed);
    assert!(
        snapshot.error.as_deref().unwrap_or("").contains("取消"),
        "进度错误同源:{snapshot:?}"
    );
    // 取消发生在 start 等待:进度如实停在第 1 帧 0 包 start 步
    assert_eq!(
        (snapshot.frame, snapshot.packet, snapshot.step),
        (1, 0, "start"),
        "{snapshot:?}"
    );
}

/// 取消旗标属于一次上传的生命周期:begin 时清零,上次取消的残留
/// 不得毒化下一次上传(socket 侧 lcd_cancel → 状态机复位的语义)。
#[test]
fn cancel_flag_is_cleared_when_a_new_upload_begins() {
    let progress = UploadCell::new();
    progress.request_cancel();
    assert!(progress.cancel_requested(), "旗标置位可查询");

    let bus = FakeBus::with(Firmware::new());
    run_upload(
        |_| Ok(()),
        &*bus,
        &one_frame_animation(),
        &config(),
        &progress,
    )
    .expect("残留的取消旗标不得中止新上传");
    assert!(!progress.cancel_requested(), "begin 清旗标");
}

// ---------------------------------------------------------------------------
// 真实启动器:后台线程跑 run_upload,进度经 UploadCell 暴露
// ---------------------------------------------------------------------------

/// 假 DInput 句柄的共享状态(记录写出;读恒静默)。
struct FakeHidState {
    written: Mutex<Vec<Vec<u8>>>,
}

/// launch 立即返回、上传在后台线程推进到 Done;DInput 通道经共享句柄
/// 发出 05 ED。进行中二连启动被拒(单线程 socket 之外的二道防线)。
#[test]
fn threaded_launcher_runs_the_upload_in_background_until_done() {
    let firmware = Firmware::new();
    let bus = FakeBus::with(Arc::clone(&firmware));
    let mut cfg = config();
    // 轮询 200ms、XInput 第 4 次 present 才出现:Switching 相位保底
    // ~600ms——忙检查与锁纪律探测都有确定的活跃窗口可撞
    cfg.poll_interval = Duration::from_millis(200);
    bus.xinput_present_from_call.store(4, Ordering::Relaxed);

    let launcher = ThreadedUploadLauncher::new(bus, cfg);
    let hid = Arc::new(FakeHidState {
        written: Mutex::new(Vec::new()),
    });
    let shared = SharedVendor::new(Box::new(FakeHidHandle {
        inner: Arc::clone(&hid),
    }));

    launcher
        .launch(Arc::clone(&shared), one_frame_animation())
        .expect("首次启动必须成功");
    // 等到确实处于活跃相位再二连:忙检查撞的是确定的"进行中"
    let active_deadline = std::time::Instant::now() + Duration::from_secs(5);
    while !launcher.snapshot().phase.is_active() {
        assert!(
            std::time::Instant::now() < active_deadline,
            "上传线程未在期限内启动"
        );
        thread::sleep(Duration::from_millis(1));
    }
    match launcher.launch(Arc::clone(&shared), one_frame_animation()) {
        Err(busy) => assert!(busy.contains("进行中"), "{busy}"),
        Ok(()) => panic!("活跃相位内的二连启动必须被拒"),
    }

    // 锁纪律:上传线程只借 DInput 句柄**一拍**发 05 ED,不得长期持锁——
    // 否则中继主循环读不到重枚举后的 ENODEV,会话不结束、imu_streaming
    // 不落 false(忙窗口内探测开一条命令通道,必须立刻拿得到锁)
    let probe_shared = Arc::clone(&shared);
    let (probe_tx, probe_rx) = std::sync::mpsc::channel();
    thread::spawn(move || {
        let sent = probe_shared
            .transport(Duration::from_millis(1))
            .send(&[0x05, 0x0f, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        let _ = probe_tx.send(sent);
    });
    // 期限(250ms)远短于活跃窗口(≥600ms):若上传线程长期持锁,
    // 探测在窗口内必拿不到锁 → 红
    probe_rx
        .recv_timeout(Duration::from_millis(250))
        .expect("共享句柄的锁在上传期间必须可拿(只借一拍)")
        .expect("探测命令应当写成功");

    // 轮询到终态:先等线程开跑(离开 idle),再等离开活跃相位
    //(全假件 + 毫秒级节奏,5s 上限足够宽)
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    let snapshot = loop {
        let snapshot = launcher.snapshot();
        let terminal = snapshot.phase != UploadPhase::Idle && !snapshot.phase.is_active();
        if terminal {
            break snapshot;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "上传未在期限内到达终态:{snapshot:?}"
        );
        thread::sleep(Duration::from_millis(5));
    };
    assert_eq!(snapshot.phase, UploadPhase::Done, "{snapshot:?}");
    assert_eq!(snapshot.frames_total, 1);
    assert_eq!(snapshot.packet, 985);

    // 后台线程经共享句柄发过 05 ED(DInput 命令通道)
    let written = hid.written.lock().unwrap().clone();
    assert!(!written.is_empty(), "05 ED 必须经共享句柄发出");
    assert!(
        written.iter().any(|w| w.starts_with(&[0x05, 0xED])),
        "05 ED 必须经共享句柄发出，实际 written={written:?}"
    );
    // 全序列照常完成(989 笔 usbfs 写)
    assert_eq!(firmware.sent().len(), 989);
}

/// 共享句柄到假 DInput 设备的桥(Box<dyn HidDevice> 需要独占;状态在
/// 内部 Arc 里,测试主线程可直接读记录)。
struct FakeHidHandle {
    inner: Arc<FakeHidState>,
}

impl std::io::Read for FakeHidHandle {
    fn read(&mut self, _buf: &mut [u8]) -> std::io::Result<usize> {
        Err(io::Error::new(io::ErrorKind::WouldBlock, "静默"))
    }
}

impl std::io::Write for FakeHidHandle {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.inner.written.lock().unwrap().push(buf.to_vec());
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// 真机固件 quirk:重复 D0/D1/D2 回显过滤、EndAll 接受 D3、单步超时重试
// ---------------------------------------------------------------------------

#[test]
fn duplicate_d0_d1_d2_echoes_are_filtered_and_end_all_waits_for_its_own_reply() {
    let outcome = run_with(&one_frame_animation(), &config(), |fw, _, _, _| {
        fw.duplicate_echoes.store(true, Ordering::Relaxed);
    });
    outcome.result.expect("重复回显必须被过滤且正常完成");
    assert_eq!(outcome.usb_frames.len(), 989, "无额外重发,989 次写");
    assert_eq!(outcome.progress.snapshot().phase, UploadPhase::Done);
    assert_eq!(outcome.progress.snapshot().packet, 985);
    assert!(
        outcome.firmware.pending.lock().unwrap().is_empty(),
        "EndAll 之前的重复 D2 必须被排空,且 EndAll 自己的 D2 应答被消费"
    );
}

#[test]
fn end_all_also_accepts_d3_reply() {
    let outcome = run_with(&one_frame_animation(), &config(), |fw, _, _, _| {
        fw.end_all_cmd_d3.store(true, Ordering::Relaxed);
    });
    outcome.result.expect("EndAll 接受 D3 应答");
    assert_eq!(outcome.progress.snapshot().phase, UploadPhase::Done);
}

#[test]
fn transient_step_timeout_retries_and_succeeds() {
    let mut cfg = config();
    cfg.timeout_retries = 2;
    let outcome = run_with(&one_frame_animation(), &cfg, |fw, _, _, _| {
        fw.timeout_once_offset.store(26 * 5, Ordering::Relaxed);
    });
    outcome.result.expect("单步偶发超时在重试上限内应成功");
    assert_eq!(outcome.usb_frames.len(), 990, "989 + 1 次超时重发");
    let at_offset: Vec<&Vec<u8>> = outcome
        .usb_frames
        .iter()
        .filter(|f| f[1] == SCREEN_CMD_DATA && u16::from_be_bytes([f[2], f[3]]) == 26 * 5)
        .collect();
    assert_eq!(at_offset.len(), 2, "超时包应恰好重发一次");
}
