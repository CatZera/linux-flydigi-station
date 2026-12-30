//! 真实传输实现的接缝测试:不碰硬件,用"假 hidraw 集合 + 可独立双开的
//! 假设备句柄"驱动 HidrawTransport 的完整 transact 路径——
//! 写命令帧、输入流里扫应答、超时、帧校验、设备缺失。
//!
//! 传输打开节点的形态与真机一致:读侧与写侧各持一个独立打开的句柄
//! (内核 hidraw 把每条输入 report 投递到每一个打开的文件:读侧独立
//! 扫流,写侧只管发命令,互不阻塞)。

use std::cell::Cell;
use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use lfd_station_protocol::command::{
    CMD_GET_DEVICE_INFO, CMD_HAPTIC, CMD_SLEEP_TIME, SLEEP_SUB_GET, encode_command_frame,
};
use lfd_stationctl::transport::{CommandTransport, HidrawTransport};
use lfd_station_device::arbitration::DeviceClaim;
use lfd_station_device::hid::{HidDevice, HidrawNode, HidrawSource};

/// 接口 2(vendor 0xFFA0)真实描述符,44 字节,逐字转抄 PROTOCOL.md 附录。
const IFACE2_VENDOR_FFA0: &[u8] = &[
    0x06, 0xa0, 0xff, 0x09, 0x01, 0xa1, 0x01, 0x09, 0x03, 0x85, 0x04, 0x15, 0x80, 0x25, 0x7f, 0x35,
    0x00, 0x45, 0xff, 0x75, 0x08, 0x95, 0x1f, 0x81, 0x02, 0x09, 0x05, 0x85, 0x05, 0x15, 0x80, 0x25,
    0x7f, 0x35, 0x00, 0x45, 0xff, 0x75, 0x08, 0x95, 0x1f, 0x91, 0x02, 0xc0,
];

/// PROTOCOL.md 附录逐字转抄的真实 236 应答(底座连接)。
const REAL_REPLY_236: [u8; 32] = [
    0x04, 0xff, 0xf0, 0x54, 0x00, 0x07, 0xce, 0x96, 0x54, 0x35, 0x68, 0x04, 0x02, 0x00, 0x02, 0xec,
    0x00, 0x00, 0xe3, 0x00, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
];

/// 普通输入状态帧(byte 15 = 0x1a,不在回显集合)。
const PLAIN_INPUT_FRAME: [u8; 32] = [
    0x04, 0xfe, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x1a,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
];

/// `05 F2 03`(睡眠时间读)的实测应答形态:payload 回显 `f2 03` 在偏移 3,
/// 值 15 在 byte 5;byte 15 = 0,不走 byte-15 回显(protocol 测试同款样本)。
const REPLY_F2_GET: [u8; 32] = [
    0x04, 0xff, 0xf0, 0xf2, 0x03, 0x0f, 0xff, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0,
];

/// 参考实现 `read_device_info` 实发的命令帧(legacy.py L142)。
const EXPECTED_COMMAND: [u8; 12] = [0x05, 0xec, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

/// 假手柄:测试向 `incoming` 推帧(模拟推流与应答),设备写出的命令
/// 记进 `written` 供断言。
#[derive(Clone)]
struct FakePad {
    incoming_tx: mpsc::Sender<Vec<u8>>,
    incoming_rx: Arc<Mutex<mpsc::Receiver<Vec<u8>>>>,
    written: Arc<Mutex<Vec<Vec<u8>>>>,
}

impl FakePad {
    fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            incoming_tx: tx,
            incoming_rx: Arc::new(Mutex::new(rx)),
            written: Arc::new(Mutex::new(Vec::new())),
        }
    }

    /// 模拟设备向输入流推一帧。
    fn push_frame(&self, frame: &[u8]) {
        self.incoming_tx.send(frame.to_vec()).unwrap();
    }

    /// 设备写出的全部命令帧。
    fn written(&self) -> Vec<Vec<u8>> {
        self.written.lock().unwrap().clone()
    }
}

/// 一个假设备句柄:读 = 阻塞等下一帧,写 = 记录命令字节。
/// 与内核 hidraw 一样,每次 open 得到独立的句柄。
struct FakePadHandle {
    pad: FakePad,
}

impl Read for FakePadHandle {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self.pad.incoming_rx.lock().unwrap().try_recv() {
            Ok(frame) => {
                let n = buf.len().min(frame.len());
                buf[..n].copy_from_slice(&frame[..n]);
                Ok(n)
            }
            Err(mpsc::TryRecvError::Empty) => Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "无立即可用输入帧",
            )),
            Err(mpsc::TryRecvError::Disconnected) => {
                Err(io::Error::new(io::ErrorKind::NotConnected, "设备已拔出"))
            }
        }
    }
}

impl Write for FakePadHandle {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.pad.written.lock().unwrap().push(buf.to_vec());
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// 假 hidraw 集合:默认一个 vendor 节点;`present=false` 模拟手柄不在。
struct FakePadSource {
    pad: FakePad,
    present: bool,
    open_calls: Cell<usize>,
    open_nonblocking_calls: Cell<usize>,
}

impl FakePadSource {
    fn new(pad: FakePad, present: bool) -> Self {
        Self {
            pad,
            present,
            open_calls: Cell::new(0),
            open_nonblocking_calls: Cell::new(0),
        }
    }
}

impl HidrawSource for FakePadSource {
    fn nodes(&self) -> Vec<HidrawNode> {
        if !self.present {
            return Vec::new();
        }
        vec![HidrawNode {
            name: "hidraw5".to_string(),
            dev_path: PathBuf::from("/dev/hidraw5"),
            report_descriptor: IFACE2_VENDOR_FFA0.to_vec(),
        }]
    }

    fn open(&self, _node: &HidrawNode) -> io::Result<Box<dyn HidDevice>> {
        self.open_calls.set(self.open_calls.get() + 1);
        Ok(Box::new(FakePadHandle {
            pad: self.pad.clone(),
        }))
    }

    fn open_nonblocking(&self, _node: &HidrawNode) -> io::Result<Box<dyn HidDevice>> {
        self.open_nonblocking_calls
            .set(self.open_nonblocking_calls.get() + 1);
        Ok(Box::new(FakePadHandle {
            pad: self.pad.clone(),
        }))
    }
}

fn test_claim(tag: &str) -> DeviceClaim {
    DeviceClaim::try_claim_at(std::env::temp_dir().join(format!(
        "lfd-stationctl-transport-{tag}-{}",
        std::process::id()
    )))
    .expect("测试锁文件申请必须成功")
}

#[test]
fn transact_scans_the_input_stream_until_the_echo_matches() {
    let pad = FakePad::new();
    let source = FakePadSource::new(pad.clone(), true);

    // 设备行为:持续推普通输入帧,命令帧写出后夹带一条 236 应答。
    // (真实节奏是 500–1000 Hz 的流,这里三条帧足够表达"应答混在流里")
    pad.push_frame(&PLAIN_INPUT_FRAME);
    pad.push_frame(&PLAIN_INPUT_FRAME);
    pad.push_frame(&REAL_REPLY_236);

    let mut transport = HidrawTransport::open(&source, test_claim("scan"))
        .expect("假设备必须被发现并打开")
        .with_timeout(Duration::from_secs(2));
    assert_eq!(source.open_calls.get(), 0, "不得调用阻塞 open()");
    assert_eq!(
        source.open_nonblocking_calls.get(),
        1,
        "只需调用一次 open_nonblocking()"
    );

    let reply = transport
        .transact(&encode_command_frame(CMD_GET_DEVICE_INFO, &[]))
        .expect("必须在流中等到 byte 15 回显对齐的应答");

    assert_eq!(reply, REAL_REPLY_236.to_vec());
    assert_eq!(pad.written(), vec![EXPECTED_COMMAND.to_vec()]);
}

#[test]
fn silence_times_out_with_the_configured_deadline() {
    let pad = FakePad::new();
    let source = FakePadSource::new(pad.clone(), true);

    let mut transport = HidrawTransport::open(&source, test_claim("timeout"))
        .unwrap()
        .with_timeout(Duration::from_millis(100));

    let started = std::time::Instant::now();
    let err = transport
        .transact(&encode_command_frame(CMD_GET_DEVICE_INFO, &[]))
        .expect_err("设备静默必须超时报错");
    assert_eq!(err.kind(), io::ErrorKind::TimedOut);
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "超时必须来自注入的期限,而不是默认值"
    );
}

#[test]
fn malformed_command_frames_are_rejected_before_touching_the_device() {
    let pad = FakePad::new();
    let source = FakePadSource::new(pad.clone(), true);
    let mut transport = HidrawTransport::open(&source, test_claim("malformed"))
        .unwrap()
        .with_timeout(Duration::from_millis(200));

    // 短帧、错误前缀都不允许写到设备
    for bad in [
        vec![0x05u8, 0xec],                               // 长度不对
        vec![0xa5u8, 0xec, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], // XInput 方言前缀
    ] {
        let err = transport.transact(&bad).expect_err("坏帧必须被拒绝");
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        let err = transport.send(&bad).expect_err("只写路径同样拒绝坏帧");
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
    }
    assert!(pad.written().is_empty(), "坏帧一个字节都不该写出去");
}

/// 只写不等回显的发送路径(参考实现把 `05 0F` 当 fire-and-forget:0x0F
/// 不在 byte-15 回显集合里,走 transact 必然白等 2s 超时)。设备一个字
/// 节都不推时 send 也必须立即成功。
#[test]
fn send_writes_the_frame_without_waiting_for_any_reply() {
    let pad = FakePad::new();
    let source = FakePadSource::new(pad.clone(), true);
    // 注意:不 push 任何帧——设备静默
    let mut transport = HidrawTransport::open(&source, test_claim("send"))
        .unwrap()
        .with_timeout(Duration::from_secs(2));

    let rumble = encode_command_frame(CMD_HAPTIC, &[0x80, 0xff]);
    let started = std::time::Instant::now();
    transport
        .send(&rumble)
        .expect("只写路径不等任何应答,必须立刻成功");
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "send 不得等待应答期限(耗时 {:?})",
        started.elapsed()
    );
    assert_eq!(pad.written(), vec![rumble.to_vec()]);
}

/// payload 回显事务(F2 族):应答不走 byte-15 回显,以偏移 3 的 payload
/// 前缀对齐。普通输入帧照常跳过,直到等来匹配帧。
#[test]
fn payload_echo_transact_scans_until_prefix_matches() {
    let pad = FakePad::new();
    let source = FakePadSource::new(pad.clone(), true);
    pad.push_frame(&PLAIN_INPUT_FRAME);
    pad.push_frame(&PLAIN_INPUT_FRAME);
    pad.push_frame(&REPLY_F2_GET);

    let mut transport = HidrawTransport::open(&source, test_claim("payload"))
        .unwrap()
        .with_timeout(Duration::from_secs(2));

    let command = encode_command_frame(CMD_SLEEP_TIME, &[SLEEP_SUB_GET]);
    let reply = transport
        .transact_payload_echo(&command, &[0xf2, 0x03])
        .expect("必须在流中等到 payload 回显对齐的应答");

    assert_eq!(reply, REPLY_F2_GET.to_vec());
    assert_eq!(pad.written(), vec![command.to_vec()]);
}

/// payload 回显事务在设备静默时按注入期限超时,不挂在默认 2s 上。
#[test]
fn payload_echo_silence_times_out_with_the_configured_deadline() {
    let pad = FakePad::new();
    let source = FakePadSource::new(pad.clone(), true);
    let mut transport = HidrawTransport::open(&source, test_claim("payload-timeout"))
        .unwrap()
        .with_timeout(Duration::from_millis(100));

    let command = encode_command_frame(CMD_SLEEP_TIME, &[SLEEP_SUB_GET]);
    let started = std::time::Instant::now();
    let err = transport
        .transact_payload_echo(&command, &[0xf2, 0x03])
        .expect_err("设备静默必须超时报错");
    assert_eq!(err.kind(), io::ErrorKind::TimedOut);
    assert!(started.elapsed() < Duration::from_secs(2));
}

#[test]
fn absent_device_is_a_clear_not_found() {
    let source = FakePadSource::new(FakePad::new(), false);

    let err = HidrawTransport::open(&source, test_claim("absent"))
        .expect_err("手柄不在必须报错而不是挂起");
    assert_eq!(err.kind(), io::ErrorKind::NotFound);
    assert!(
        err.to_string().contains("Apex 4"),
        "错误信息要点名设备:{err}"
    );
}

/// blob 读的流式形态:transact 取回首条 parcel 应答后,后续 parcel 用
/// wait_reply 逐条等(跳过普通输入帧);drain_pending 排空队列后,
/// 下一次等待不受残留帧污染(尾随 parcel 防护)。
#[test]
fn wait_reply_streams_parcels_and_drain_clears_the_queue() {
    let pad = FakePad::new();
    let source = FakePadSource::new(pad.clone(), true);

    let parcel = |index: u8| {
        let mut frame = [0u8; 32];
        frame[0] = 0x04;
        frame[1] = 0xff;
        frame[2] = 0xf0;
        frame[3] = index;
        frame[5] = index;
        frame[15] = 235;
        frame.to_vec()
    };

    pad.push_frame(&PLAIN_INPUT_FRAME);
    pad.push_frame(&parcel(0));
    pad.push_frame(&PLAIN_INPUT_FRAME);
    pad.push_frame(&parcel(1));
    // 尾随的旧 parcel:读完两个包后还挂在队列里
    pad.push_frame(&parcel(1));

    let mut transport = HidrawTransport::open(&source, test_claim("stream"))
        .unwrap()
        .with_timeout(Duration::from_millis(200));

    // 首条:transact(写 05 EB 后扫到 235 应答,普通帧被跳过)
    let first = transport
        .transact(&encode_command_frame(235, &[0]))
        .expect("首条 parcel 应答必须等到");
    assert_eq!(first[3], 0);

    // 后续:wait_reply 不再发命令
    let second = transport.wait_reply(235).expect("第二条 parcel 必须等到");
    assert_eq!(second[3], 1);
    assert_eq!(pad.written().len(), 1, "wait_reply 不得写出命令");

    // 给读线程留出交付尾随 parcel 的时间(真机上这是"最后 parcel 后
    // 约 30 ms 再排一次"的窗口),然后排空:残留必须被丢弃
    std::thread::sleep(Duration::from_millis(50));
    transport.drain_pending();
    let err = transport.wait_reply(235).expect_err("排空后必须静默超时");
    assert_eq!(err.kind(), io::ErrorKind::TimedOut);
}

// ---------------------------------------------------------------------------
// LED 分块写帧:05 33 data 帧长 14 字节,其 ack 的回显是 231(E7,
// start 命令的 id)而不是 51——transact 必须按写应答族等应答。
// ---------------------------------------------------------------------------

use lfd_station_protocol::command::SPECIFY_CONFIG_ID;
use lfd_station_protocol::led::{LED_PARCEL_LEN, encode_led_parcel};

/// LED data 命令(05 33)的 ack 回显 231:等 {234, 231, 51} 族而不是
/// 字面 51,普通输入帧照旧跳过。
#[test]
fn parcel_data_command_waits_for_the_write_ack_family() {
    let pad = FakePad::new();
    let source = FakePadSource::new(pad.clone(), true);

    // 设备行为:两条普通输入帧后夹带第 5 块(1-based)的写 ack
    let mut ack = [0u8; 32];
    ack[0] = 0x04;
    ack[15] = 0xe7; // 回显 231,不是 51
    ack[3] = 5;
    pad.push_frame(&PLAIN_INPUT_FRAME);
    pad.push_frame(&PLAIN_INPUT_FRAME);
    pad.push_frame(&ack);

    let mut transport = HidrawTransport::open(&source, test_claim("parcel"))
        .expect("假设备必须被发现并打开")
        .with_timeout(Duration::from_secs(2));

    let mut data = [0u8; LED_PARCEL_LEN];
    data[0] = 0x00;
    data[1] = 0x02;
    let frame = encode_led_parcel(4, &data); // 发送侧 0-based:第 5 块

    let reply = transport
        .transact(&frame)
        .expect("必须在流中等到写应答族的 ack");
    assert_eq!(reply, ack.to_vec());
    assert_eq!(pad.written(), vec![frame.to_vec()]);
}

/// 14 字节分块帧必须在 byte 0 有 05 前缀、byte 12 有 A0 标记;
/// 形态不对的一个字节都不许写到设备。
#[test]
fn malformed_parcel_frames_are_rejected_before_touching_the_device() {
    let pad = FakePad::new();
    let source = FakePadSource::new(pad.clone(), true);
    let mut transport = HidrawTransport::open(&source, test_claim("parcel-malformed"))
        .unwrap()
        .with_timeout(Duration::from_millis(200));

    let mut bad = encode_led_parcel(0, &[0u8; LED_PARCEL_LEN]);
    bad[12] = SPECIFY_CONFIG_ID + 1; // A0 标记被破坏
    let err = transport.transact(&bad).expect_err("坏分块帧必须被拒绝");
    assert_eq!(err.kind(), io::ErrorKind::InvalidInput);

    let mut bad_prefix = encode_led_parcel(0, &[0u8; LED_PARCEL_LEN]);
    bad_prefix[0] = 0xa5; // XInput 方言前缀
    let err = transport
        .transact(&bad_prefix)
        .expect_err("坏前缀必须被拒绝");
    assert_eq!(err.kind(), io::ErrorKind::InvalidInput);

    assert!(pad.written().is_empty(), "坏帧一个字节都不该写出去");
}

/// data parcel 的 A0 标记被清零后是"零尾"形态,但命令字节仍是数据
/// 命令(33)——零尾只属于写族 start(05 EA/05 E7),不属于任何合法
/// data 帧,一个字节都不许写到设备。出帧校验与应答等待共用协议侧
/// `command::expects_write_ack` 这一条判据(14 字节帧必须是分块写
/// 序列帧),校验不再单独复述一份宽松的帧形状。
#[test]
fn zero_tail_frame_with_a_data_command_is_rejected() {
    let pad = FakePad::new();
    let source = FakePadSource::new(pad.clone(), true);
    let mut transport = HidrawTransport::open(&source, test_claim("zero-tail"))
        .unwrap()
        .with_timeout(Duration::from_millis(200));

    let mut broken = encode_led_parcel(0, &[0u8; LED_PARCEL_LEN]);
    broken[12] = 0; // A0 标记被清零:零尾 + 数据命令,不是任何合法形态
    let err = transport
        .transact(&broken)
        .expect_err("零尾帧 + 数据命令必须被拒绝");
    assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
    assert!(pad.written().is_empty(), "坏帧一个字节都不该写出去");
}

// ---------------------------------------------------------------------------
// config/LED 写 start 帧的 ack 家族(工单 12):`05 EA`/`05 E7` start 的
// ack 回显落在写应答族 {234,231,51}(笔记 06 §4:config 写 acks
// `r[15]∈{234,231,51}`;LED 实测 231)——start 帧也必须按族等,
// 只盯字面命令字节会在设备回 231/51 时白等超时。
// ---------------------------------------------------------------------------

use lfd_station_protocol::blob::encode_config_write_start;
use lfd_station_protocol::command::CMD_WRITE_CONFIG_START;
use lfd_station_protocol::led::encode_led_write_start;

/// config start(05 EA)的 ack 回显 231(族成员而非字面 234):transact
/// 必须等到并返回该帧,普通输入帧照旧跳过。
#[test]
fn config_write_start_waits_for_the_write_ack_family() {
    let pad = FakePad::new();
    let source = FakePadSource::new(pad.clone(), true);

    let mut ack = [0u8; 32];
    ack[0] = 0x04;
    ack[15] = 231; // 族成员:config start 的 ack 不一定回显 234
    ack[3] = 0xff; // 头包 ack
    pad.push_frame(&PLAIN_INPUT_FRAME);
    pad.push_frame(&ack);

    let mut transport = HidrawTransport::open(&source, test_claim("cfg-start"))
        .expect("假设备必须被发现并打开")
        .with_timeout(Duration::from_secs(2));

    let frame = encode_config_write_start(79, 0);
    let reply = transport
        .transact(&frame)
        .expect("必须在流中等到写应答族的头包 ack");
    assert_eq!(reply, ack.to_vec());
    assert_eq!(pad.written(), vec![frame.to_vec()]);
}

/// LED start(05 E7)的 ack 回显 234(族成员而非字面 231)同样要接受:
/// 族匹配是 {234,231,51} 全集,两个 start 命令同一规则。
#[test]
fn led_write_start_also_matches_the_full_ack_family() {
    let pad = FakePad::new();
    let source = FakePadSource::new(pad.clone(), true);

    let mut ack = [0u8; 32];
    ack[0] = 0x04;
    ack[15] = CMD_WRITE_CONFIG_START; // 234
    ack[3] = 0xff;
    pad.push_frame(&ack);

    let mut transport = HidrawTransport::open(&source, test_claim("led-start"))
        .expect("假设备必须被发现并打开")
        .with_timeout(Duration::from_secs(2));

    let frame = encode_led_write_start(0, 50);
    let reply = transport
        .transact(&frame)
        .expect("LED start 的族内 ack(234)必须等到");
    assert_eq!(reply, ack.to_vec());
}
