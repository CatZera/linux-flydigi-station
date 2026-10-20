//! CLI 接缝(spec Testing Decisions #3)——`config dump` 的 blob 读路径,
//! 对着假传输层按 79×10B 分包脚本化回放,含陷阱样本(乱序、1-based、
//! 尾随 parcel、缺包)。应答帧布局 = 笔记 06:回显 r[15]、序号 r[3]、
//! 10 B 数据 r[5..14];blob 布局 = 笔记 06 §3(config 790 B)。

use apex4_protocol::command::encode_command_frame;
use apex4ctl::config::read_config_blob;
use apex4ctl::transport::FakeTransport;

/// 按笔记 06 §3 的偏移表构造一份布局忠实的 790B config blob 金样本
/// (v3.0 头 + 随机 id + 出厂标题),期望值独立于实现。
fn golden_config_blob() -> Vec<u8> {
    let mut blob = vec![0xffu8; 790];
    blob[0] = 0x00;
    blob[1] = 0x03; // protoVersion v3.0,LE → 00 03
    blob[2] = 0x4d; // packageCount 77(固件笔误,实传 79 parcel)
    blob[225] = 0xab;
    blob[226] = 0xcd; // dataVersion = 随机 id
    let title: Vec<u16> = "常规游戏配置".encode_utf16().collect();
    for (i, unit) in title.iter().enumerate() {
        blob[770 + i * 2] = (*unit & 0xff) as u8;
        blob[771 + i * 2] = (*unit >> 8) as u8;
    }
    blob
}

/// 把 blob 切成 parcel 应答帧流。`base` = 序号口径(0 或 1)。
fn parcel_frames(blob: &[u8], echo: u8, base: u8) -> Vec<Vec<u8>> {
    blob.chunks(10)
        .enumerate()
        .map(|(i, chunk)| {
            let mut frame = vec![0u8; 32];
            frame[0] = 0x04;
            frame[1] = 0xff;
            frame[2] = 0xf0;
            frame[3] = base + i as u8;
            frame[5..5 + chunk.len()].copy_from_slice(chunk);
            frame[15] = echo;
            frame
        })
        .collect()
}

/// 快乐路径:一条 `05 EB <slot>` 命令,79 个 parcel 按序回放,
/// 拼装结果与金样本逐字节一致;命令帧只发出一次。
#[test]
fn config_blob_is_read_as_79_parcels_and_reassembled_exactly() {
    let blob = golden_config_blob();
    let mut fake = FakeTransport::new();
    for frame in parcel_frames(&blob, 235, 0) {
        fake.push_reply(frame);
    }

    let read = read_config_blob(&mut fake, 0).expect("79 包回放必须拼装成功");

    assert_eq!(read, blob, "拼装结果必须与金样本逐字节一致");
    assert_eq!(read.len(), 790);
    // 命令只发一条:05 EB 00 + 零填充
    assert_eq!(
        fake.sent(),
        vec![encode_command_frame(235, &[0]).to_vec()],
        "parcel 流是一条命令换一串应答,不得逐包发命令"
    );
}

/// parcel 可能乱序到达(mac BlobAssembler 按序号重排的先例):确定的
/// 乱序回放(奇数序号先、偶数后、首包夹在中间)必须拼出同一份 blob。
#[test]
fn out_of_order_parcels_are_reassembled_by_index() {
    let blob = golden_config_blob();
    let mut frames = parcel_frames(&blob, 235, 0);
    // 确定性乱序:1,3,5..77, 0,2,4..78
    let mut shuffled: Vec<Vec<u8>> = Vec::new();
    for frame in frames.iter().skip(1).step_by(2) {
        shuffled.push(frame.clone());
    }
    for frame in frames.iter().step_by(2) {
        shuffled.push(frame.clone());
    }

    let mut fake = FakeTransport::new();
    for frame in shuffled {
        fake.push_reply(frame);
    }

    assert_eq!(read_config_blob(&mut fake, 0).unwrap(), blob);
}

/// 序号口径冲突防护:1-based 回放(序号 1..=79)必须拼出与 0-based
/// 同一份 blob——组装只看连续覆盖,两种口径都可服务。
#[test]
fn one_based_index_stream_reads_the_same_blob() {
    let blob = golden_config_blob();
    let mut fake = FakeTransport::new();
    for frame in parcel_frames(&blob, 235, 1) {
        fake.push_reply(frame);
    }

    assert_eq!(read_config_blob(&mut fake, 0).unwrap(), blob);
}

/// 陷阱 1(尾随 parcel):config 读完成后设备再吐两条最后序号的旧
/// parcel;随后的 LED 读必须不受污染(收尾排空把残留丢弃)。
#[test]
fn trailing_parcels_do_not_leak_into_the_next_blob_read() {
    use apex4ctl::config::read_led_blob;

    let config = golden_config_blob();
    let led: Vec<u8> = (0..500).map(|i| (i % 251) as u8).collect();

    let mut fake = FakeTransport::new();
    for frame in parcel_frames(&config, 235, 0) {
        fake.push_reply(frame);
    }
    // 读完 79 包后,设备又吐了两条 78 号旧 parcel(尾随)
    let mut trailing = parcel_frames(&config, 235, 0);
    fake.push_reply(trailing.pop().unwrap());
    fake.push_reply(trailing.pop().unwrap());

    assert_eq!(read_config_blob(&mut fake, 0).unwrap(), config);

    // LED 读:此时才把 LED 应答入队(设备的应答跟着命令走)
    for frame in parcel_frames(&led, 229, 0) {
        fake.push_reply(frame);
    }
    assert_eq!(read_led_blob(&mut fake, 0).unwrap(), led);
}

/// 缺包:只有 78 个 parcel,组装不可能完整——等待耗尽(设备静默)
/// 的超时错误必须上抛,绝不交付残缺 blob。
#[test]
fn missing_parcel_is_an_error_not_a_truncated_blob() {
    let blob = golden_config_blob();
    let mut fake = FakeTransport::new();
    let mut frames = parcel_frames(&blob, 235, 0);
    frames.remove(40); // 丢一个中间包
    for frame in frames {
        fake.push_reply(frame);
    }

    let err = read_config_blob(&mut fake, 0).expect_err("缺包必须报错");
    assert_eq!(err.kind(), std::io::ErrorKind::TimedOut);
}

/// 同序号不同数据的 parcel = 数据流自相矛盾:宁可 InvalidData 也不
/// 任选其一(串槽污染正是这种静默选择造成的)。
#[test]
fn conflicting_parcel_data_is_rejected() {
    let blob = golden_config_blob();
    let mut fake = FakeTransport::new();
    let mut frames = parcel_frames(&blob, 235, 0);
    let real_first = frames.remove(0);
    let mut forged = real_first.clone();
    forged[5] ^= 0xff;
    fake.push_reply(real_first);
    for frame in frames.drain(..38) {
        fake.push_reply(frame);
    }
    fake.push_reply(forged); // 篡改包夹在流中间,必须在完成前被读到
    for frame in frames {
        fake.push_reply(frame);
    }

    let err = read_config_blob(&mut fake, 0).expect_err("冲突 parcel 必须报错");
    assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
    assert!(err.to_string().contains("0"), "错误要指出冲突序号:{err}");
}

// ---- dump:元数据 + 双 blob 导出成一个备份文件 ----

use apex4_protocol::command::CMD_GET_DEVICE_INFO;
use apex4ctl::config::run_config_dump;

/// PROTOCOL.md 附录逐字转抄的真实 236 应答(底座连接)——dump 元数据的
/// 设备/固件来源。mac = 07:ce:96:54,固件 6.8.3.5,DeviceType 84。
const REAL_REPLY_236: [u8; 32] = [
    0x04, 0xff, 0xf0, 0x54, 0x00, 0x07, 0xce, 0x96, 0x54, 0x35, 0x68, 0x04, 0x02, 0x00, 0x02, 0xec,
    0x00, 0x00, 0xe3, 0x00, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
];

/// 按笔记 06 §2 构造出厂默认 LED blob(V2.0,500 B):gradient、
/// speed/brightness 50、4 组、每组前三个单元蓝/红/绿(通道 0–100)。
fn factory_led_blob() -> Vec<u8> {
    let mut led = vec![0xffu8; 500];
    led[0] = 0x00;
    led[1] = 0x02; // version 00 02
    led[2] = 0x00; // type
    led[3] = 0x00; // loop_start
    led[4] = 0x02; // loop_end = 颜色数-1(gradient)
    led[5] = 50;
    led[6] = 50; // speed / brightness
    led[7] = 0x04; // rgb_num
    led[8] = 0x03; // mode 3 = gradient
    for group in 0..4usize {
        let base = 20 + group * 30;
        let units: [(u8, u8, u8); 3] = [(0, 0, 100), (100, 0, 0), (0, 100, 0)];
        for (u, (r, g, b)) in units.iter().enumerate() {
            let at = base + u * 3;
            led[at] = *r;
            led[at + 1] = *g;
            led[at + 2] = *b;
        }
    }
    led
}

/// 一次完整 dump 的应答脚本:236 设备信息 → 79 包 config → 50 包 LED。
/// 用 react 挂到命令上:应答跟着命令走,读 config 后的排空不会误伤
/// 尚未触发的 LED 应答(与真机因果一致)。
fn dump_script(fake: &mut FakeTransport, config: &[u8], led: &[u8]) {
    fake.react(236, [REAL_REPLY_236.to_vec()]);
    fake.react(235, parcel_frames(config, 235, 0));
    fake.react(229, parcel_frames(led, 229, 0));
}

/// dump 文件金样本:头 30 字节按成文格式手写(工单 11 是 12/13 的地基,
/// 布局独立于实现),随后 config blob、LED blob 原样顺序存放。
#[test]
fn dump_file_matches_the_documented_layout_byte_for_byte() {
    let config = golden_config_blob();
    let led = factory_led_blob();
    let mut fake = FakeTransport::new();
    dump_script(&mut fake, &config, &led);

    let dump = run_config_dump(&mut fake, 0, 1_769_000_000).expect("dump 必须成功");

    // 手写期望头:magic APX4DUMP | 版本 1 LE | 槽 0 | DeviceType 84 |
    // MAC | 固件原始两字节 | 时间 1769000000 = 0x69860B00 LE |
    // config 790 = 0x0316 LE | LED 500 = 0x01F4 LE
    let expected_header: [u8; 30] = [
        0x41, 0x50, 0x58, 0x34, 0x44, 0x55, 0x4d, 0x50, // "APX4DUMP"
        0x01, 0x00, // 格式版本 1
        0x00, // 槽 0
        0x54, // DeviceType 84 = Apex 4
        0x07, 0xce, 0x96, 0x54, // MAC 原始 4 字节
        0x35, 0x68, // 固件原始两字节
        0x40, 0xcc, 0x70, 0x69, 0x00, 0x00, 0x00, 0x00, // 1769000000 = 0x6970CC40,u64 LE
        0x16, 0x03, // 790 LE
        0xf4, 0x01, // 500 LE
    ];
    assert_eq!(&dump.file_bytes[..30], &expected_header);
    assert_eq!(dump.file_bytes.len(), 30 + 790 + 500);
    assert_eq!(&dump.file_bytes[30..820], &config[..]);
    assert_eq!(&dump.file_bytes[820..], &led[..]);
    assert_eq!(dump.config_len, 790);
    assert_eq!(dump.led_len, 500);

    // 命令序:info → config → LED(config 先读,避开"LED 读后同 id
    // config 读返回上一次"的陷阱)
    let sent = fake.sent();
    assert_eq!(sent.len(), 3);
    assert_eq!(
        sent[0],
        encode_command_frame(CMD_GET_DEVICE_INFO, &[]).to_vec()
    );
    assert_eq!(sent[1], encode_command_frame(235, &[0]).to_vec());
    assert_eq!(sent[2], encode_command_frame(229, &[0]).to_vec());

    // 默认文件名:可读前缀 + 槽号 + 时间戳,不覆盖旧备份
    assert!(dump.file_name.contains("slot0"), "{}", dump.file_name);
    assert!(dump.file_name.contains("1769000000"), "{}", dump.file_name);
    assert!(dump.file_name.ends_with(".ap4dump"));
}

/// 重复 dump 字节稳定:同一状态(同一脚本)、同一时间戳,两次导出
/// 逐字节一致(工单验收项"重复 dump 字节一致"的接缝侧)。
#[test]
fn repeated_dump_of_the_same_state_is_byte_identical() {
    let config = golden_config_blob();
    let led = factory_led_blob();

    let mut first = FakeTransport::new();
    dump_script(&mut first, &config, &led);
    let dump_a = run_config_dump(&mut first, 0, 1_769_000_000).unwrap();

    let mut second = FakeTransport::new();
    dump_script(&mut second, &config, &led);
    let dump_b = run_config_dump(&mut second, 0, 1_769_000_000).unwrap();

    assert_eq!(dump_a.file_bytes, dump_b.file_bytes);
}

// ---------------------------------------------------------------------------
// 工单 12:restore 的读取端——.ap4dump 解析(按 docs/dump-format.md 的
// 成文契约校验:magic/版本/总长/长度合理性),绝不写死 790/500。
// ---------------------------------------------------------------------------

use apex4ctl::config::parse_dump_file;

/// 手写一份合法 dump 文件(头 30 字节逐字节手写自成文格式,不经过
/// encode_dump_file——期望值必须独立于实现):槽 0、DeviceType 84、
/// config 790、LED 500、时间戳 1769000000。
fn handwritten_dump_file(config: &[u8], led: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(30 + config.len() + led.len());
    bytes.extend_from_slice(b"APX4DUMP");
    bytes.extend_from_slice(&1u16.to_le_bytes()); // format_ver
    bytes.push(0); // slot
    bytes.push(84); // device_type
    bytes.extend_from_slice(&[0x07, 0xce, 0x96, 0x54]); // mac
    bytes.extend_from_slice(&[0x35, 0x68]); // firmware
    bytes.extend_from_slice(&1_769_000_000u64.to_le_bytes()); // dumped_at
    bytes.extend_from_slice(&(config.len() as u16).to_le_bytes());
    bytes.extend_from_slice(&(led.len() as u16).to_le_bytes());
    bytes.extend_from_slice(config);
    bytes.extend_from_slice(led);
    bytes
}

/// 合法文件解析出全部字段;blob 按头内长度取数(不写死 790/500)。
#[test]
fn dump_file_parses_into_metadata_and_blobs_by_header_lengths() {
    let config = golden_config_blob();
    let led = factory_led_blob();
    let parsed = parse_dump_file(&handwritten_dump_file(&config, &led)).expect("合法文件必须解析");

    assert_eq!(parsed.slot, 0);
    assert_eq!(parsed.device_type, 84);
    assert_eq!(parsed.mac, [0x07, 0xce, 0x96, 0x54]);
    assert_eq!(parsed.firmware, [0x35, 0x68]);
    assert_eq!(parsed.dumped_at_unix, 1_769_000_000);
    assert_eq!(parsed.config_blob, config);
    assert_eq!(parsed.led_blob, led);
}

/// v3.1 布局(840 B config)同样可解析:读取端以头内长度为准。
#[test]
fn v31_sized_config_blob_parses_by_its_header_length() {
    let mut config = vec![0xEEu8; 840];
    config[..4].copy_from_slice(&[0x01, 0x03, 0x54, 0xff]);
    let led = factory_led_blob();
    let parsed = parse_dump_file(&handwritten_dump_file(&config, &led)).expect("840B 是合法长度");
    assert_eq!(parsed.config_blob.len(), 840);
}

/// 损坏文件逐项拒绝(docs/dump-format.md "读取端必须校验的项"),
/// 不猜、不截断、不静默接受。
#[test]
fn corrupt_dump_files_are_rejected_with_specific_errors() {
    let config = golden_config_blob();
    let led = factory_led_blob();
    let good = handwritten_dump_file(&config, &led);

    // 坏 magic
    let mut bad_magic = good.clone();
    bad_magic[0] = b'X';
    let err = parse_dump_file(&bad_magic).unwrap_err();
    assert!(err.contains("APX4DUMP"), "{err}");

    // 未知格式版本
    let mut bad_ver = good.clone();
    bad_ver[8] = 2;
    let err = parse_dump_file(&bad_ver).unwrap_err();
    assert!(err.contains("版本"), "{err}");

    // 总长与头内长度不符(截断 / 拼接)
    let err = parse_dump_file(&good[..good.len() - 1]).unwrap_err();
    assert!(err.contains("长度"), "{err}");

    // config_len 不在 {790, 840}
    let mut bad_clen = good.clone();
    let (lo, hi) = ((789u16 & 0xff) as u8, (789u16 >> 8) as u8);
    bad_clen[26] = lo;
    bad_clen[27] = hi;
    let err = parse_dump_file(&bad_clen).unwrap_err();
    assert!(err.contains("config"), "{err}");

    // led_len != 500
    let mut bad_llen = good.clone();
    let (lo, hi) = ((499u16 & 0xff) as u8, (499u16 >> 8) as u8);
    bad_llen[28] = lo;
    bad_llen[29] = hi;
    let err = parse_dump_file(&bad_llen).unwrap_err();
    assert!(err.contains("LED"), "{err}");

    // 头都不够长
    let err = parse_dump_file(&good[..29]).unwrap_err();
    assert!(!err.is_empty());
}

/// restore 的写入目标槽默认取自文件头;--slot 覆盖由上层请求承载。
#[test]
fn dump_header_slot_round_trips() {
    let config = golden_config_blob();
    let led = factory_led_blob();
    let mut bytes = handwritten_dump_file(&config, &led);
    bytes[10] = 7; // NS 模式 profile 槽
    let parsed = parse_dump_file(&bytes).unwrap();
    assert_eq!(parsed.slot, 7);
}

// ---------------------------------------------------------------------------
// 工单 12:restore 前的 diff——当前(设备)vs 目标(备份)。
// config 忽略 225..226 dataVersion(flash 保存时固件改写,笔记 06 §3.3);
// 长度不符(v3.0 790 vs v3.1 840)是布局版本冲突,拒绝写入而非硬写。
// ---------------------------------------------------------------------------

use apex4ctl::config::RestoreDiff;

/// 仅 dataVersion(225..226)不同的两份 config:不算差异(固件保存时
/// 改写该字段,笔记 06 §3.3)。
#[test]
fn data_version_difference_is_ignored_by_the_config_diff() {
    let current = golden_config_blob();
    let mut target = current.clone();
    target[225] = current[225] ^ 0xff;
    target[226] = current[226] ^ 0xff;

    let diff = RestoreDiff::compare(&current, &target, &factory_led_blob(), &factory_led_blob());

    assert_eq!(diff.config_diff_bytes, 0);
    assert_eq!(diff.led_diff_bytes, 0);
    assert!(diff.is_noop(), "仅 dataVersion 不同 = 无需写入");
    let text = diff.rendered();
    assert!(
        text.contains("dataVersion"),
        "渲染要说明忽略了 dataVersion:\n{text}"
    );
}

/// config 有一处真实差异(标题首字符)与 LED 无差异:计数 1,渲染
/// 给出偏移、旧值→新值,并按 blob 布局解码出标题变化。
#[test]
fn config_diff_counts_bytes_and_shows_the_title_change() {
    let current = golden_config_blob();
    let mut target = current.clone();
    // 标题区 770..790 UTF-16LE:改首字符
    target[770] = current[770] + 1;

    let diff = RestoreDiff::compare(&current, &target, &factory_led_blob(), &factory_led_blob());

    assert_eq!(diff.config_diff_bytes, 1);
    assert!(!diff.is_noop());
    let text = diff.rendered();
    assert!(text.contains("770"), "要给出差异偏移:\n{text}");
    assert!(text.contains("标题"), "要解码标题变化:\n{text}");
}

/// LED 差异:计数 + 模式名解码(mode 字节 blob[8],3 = 渐变、5 = 恒亮)。
#[test]
fn led_diff_counts_bytes_and_names_the_mode_change() {
    let mut target = factory_led_blob();
    target[8] = 5; // 渐变 → 恒亮
    target[20] ^= 0xff; // 颜色区也翻一位

    let diff = RestoreDiff::compare(
        &golden_config_blob(),
        &golden_config_blob(),
        &factory_led_blob(),
        &target,
    );

    assert_eq!(diff.led_diff_bytes, 2);
    let text = diff.rendered();
    assert!(text.contains("渐变"), "要给出旧模式名:\n{text}");
    assert!(text.contains("恒亮"), "要给出新模式名:\n{text}");
}

/// 长度不符 = 布局版本冲突(v3.0 790 vs v3.1 840):拒绝写入,
/// --yes 也不放行(硬冲突,不是确认级别的问题)。
#[test]
fn length_mismatch_is_a_layout_conflict_not_a_diff() {
    let v30 = golden_config_blob();
    let mut v31 = vec![0xEEu8; 840];
    v31[..790].copy_from_slice(&v30);

    let diff = RestoreDiff::compare(&v30, &v31, &factory_led_blob(), &factory_led_blob());

    assert!(diff.config_len_mismatch.is_some());
    assert!(!diff.is_noop());
    let text = diff.rendered();
    assert!(text.contains("840"), "要点名两边的长度:\n{text}");
    assert!(text.contains("拒绝"), "要说清这是拒绝写入的硬冲突:\n{text}");
}

// ---------------------------------------------------------------------------
// 工单 12:restore 写路径。帧序:diff 读(05 EB / 05 E5)→ config 写
// (05 EA start + 79×05 22)→ LED 写(05 E7 start + 50×05 33)。
// ack 家族 {234,231,51}、头包 0xFF、数据包 1-based(笔记 06 §4)。
// ---------------------------------------------------------------------------

use apex4_protocol::blob::{
    CONFIG_DATA_VERSION_OFFSET, encode_config_parcel, encode_config_write_start,
};
use apex4_protocol::led::{encode_led_parcel, encode_led_write_start};
use apex4ctl::config::{DumpFile, RestoreRequest, run_config_restore};

/// 一条写 ack:echo 与序号可注入(r[15]=echo、r[3]=序号)。
fn write_ack(echo: u8, index: u8) -> Vec<u8> {
    let mut reply = [0u8; 32];
    reply[0] = 0x04;
    reply[15] = echo;
    reply[3] = index;
    reply.to_vec()
}

/// 一次完整写事务的 ack 流:头包 0xFF + 1..=count(1-based)。
fn write_acks(echo: u8, count: usize) -> Vec<Vec<u8>> {
    std::iter::once(write_ack(echo, 0xff))
        .chain((1..=count as u8).map(|i| write_ack(echo, i)))
        .collect()
}

/// 构造一份目标备份(直接构造 DumpFile,不经导出路径)。
fn dump_of(config: &[u8], led: &[u8], slot: u8) -> DumpFile {
    DumpFile {
        slot,
        device_type: 84,
        mac: [0x07, 0xce, 0x96, 0x54],
        firmware: [0x35, 0x68],
        dumped_at_unix: 1_769_000_000,
        config_blob: config.to_vec(),
        led_blob: led.to_vec(),
    }
}

/// 与金样本有三处差异的目标 config(标题首字符 + 键表一字节 +
/// 摇杆曲线一字节),LED 改 mode 与一个颜色字节。
fn modified_target() -> (Vec<u8>, Vec<u8>) {
    let mut config = golden_config_blob();
    config[770] += 1; // 标题首字符
    config[50] ^= 0x01; // 键表区
    config[109] = 1; // 摇杆曲线 quick
    let mut led = factory_led_blob();
    led[8] = 5; // 渐变 → 恒亮
    led[20] ^= 0xff; // 颜色区
    (config, led)
}

/// 脚本化设备:当前(旧)blob 可读,写 ack 走文档族回显。
fn restore_script(fake: &mut FakeTransport, current_config: &[u8], current_led: &[u8]) {
    fake.react(235, parcel_frames(current_config, 235, 0));
    fake.react(229, parcel_frames(current_led, 229, 0));
    fake.react(234, write_acks(234, 79));
    fake.react(231, write_acks(231, 50));
}

/// 完整 --yes 往返:diff 读 2 条命令 + config 写 1+79 帧 + LED 写
/// 1+50 帧,共 133 帧;关键帧逐字节断言(写帧字节序是验收核心)。
#[test]
fn restore_with_yes_writes_config_then_led_with_exact_frame_bytes() {
    let (target_config, target_led) = modified_target();
    let current_config = golden_config_blob();
    let current_led = factory_led_blob();

    let mut fake = FakeTransport::new();
    restore_script(&mut fake, &current_config, &current_led);

    let output = run_config_restore(
        &mut fake,
        &RestoreRequest {
            dump: dump_of(&target_config, &target_led, 0),
            slot: 0,
            yes: true,
            factory: false,
        },
    )
    .expect("完整 ack 脚本必须写成功");

    let sent = fake.sent();
    assert_eq!(
        sent.len(),
        2 + 1 + 79 + 1 + 50,
        "diff 读 2 + config 1+79 + LED 1+50"
    );

    // diff 读:当前 config、当前 LED(读序 config 先,避开陷阱 2)
    assert_eq!(sent[0], encode_command_frame(235, &[0]).to_vec());
    assert_eq!(sent[1], encode_command_frame(229, &[0]).to_vec());

    // config 写 start:05 EA <N=79> A0 <slot 0>(参数序与 LED 写相反)
    assert_eq!(sent[2], encode_config_write_start(79, 0).to_vec());
    // 第 1 个数据帧:05 22 <blob[0..10]> A0 00(发送侧 0-based)
    assert_eq!(
        sent[3],
        encode_config_parcel(0, &target_config[0..10].try_into().unwrap()).to_vec()
    );
    // 最后一个数据帧:idx 78、blob[780..790]
    assert_eq!(
        sent[3 + 78],
        encode_config_parcel(78, &target_config[780..790].try_into().unwrap()).to_vec()
    );

    // LED 写 start:05 E7 <slot 0> <N=50>(LED 参数序:cfgId 在前)
    assert_eq!(sent[82], encode_led_write_start(0, 50).to_vec());
    assert_eq!(
        sent[83],
        encode_led_parcel(0, &target_led[0..10].try_into().unwrap()).to_vec()
    );
    assert_eq!(
        sent[132],
        encode_led_parcel(49, &target_led[490..500].try_into().unwrap()).to_vec()
    );

    // 输出:diff 摘要 + 断电丢失提示 + flash 保存指引(第二道确认)
    for expected in ["3 处", "断电", "config save", "--yes"] {
        assert!(
            output.contains(expected),
            "输出缺少 {expected:?}:\n{output}"
        );
    }
}

/// config 写的 ack 家族是 {234,231,51}(笔记 06 §4):start ack 回 234、
/// 数据 ack 夹杂 231/51 也必须被接受(族匹配,不盯字面 echo)。
#[test]
fn config_write_accepts_the_documented_ack_family() {
    let (target_config, target_led) = modified_target();

    let mut fake = FakeTransport::new();
    fake.react(235, parcel_frames(&golden_config_blob(), 235, 0));
    fake.react(229, parcel_frames(&factory_led_blob(), 229, 0));
    // config 写 ack:头包 234/0xFF,数据包 1..=79 轮换 234/231/51
    let mut mixed = vec![write_ack(234, 0xff)];
    for i in 1..=79u8 {
        let echo = [234u8, 231, 51][usize::from(i) % 3];
        mixed.push(write_ack(echo, i));
    }
    fake.react(234, mixed);
    fake.react(231, write_acks(231, 50));

    run_config_restore(
        &mut fake,
        &RestoreRequest {
            dump: dump_of(&target_config, &target_led, 0),
            slot: 0,
            yes: true,
            factory: false,
        },
    )
    .expect("文档族内的 ack 回显都必须被接受");
}

/// config 写数据 ack 乱序(等第 6 块时来了 5):立即报错终止,
/// 错误点名 config 与期望序号——LED 写的核对纪律在 config 写同样成立。
#[test]
fn out_of_order_config_ack_fails_the_restore_immediately() {
    let (target_config, target_led) = modified_target();

    let mut fake = FakeTransport::new();
    fake.react(235, parcel_frames(&golden_config_blob(), 235, 0));
    fake.react(229, parcel_frames(&factory_led_blob(), 229, 0));
    // config 写 ack:头包 + 1..=5 后跟一个错位的 5(乱序/上一轮残留)
    let mut acks = write_acks(234, 5);
    acks.push(write_ack(234, 5));
    fake.react(234, acks);

    let err = run_config_restore(
        &mut fake,
        &RestoreRequest {
            dump: dump_of(&target_config, &target_led, 0),
            slot: 0,
            yes: true,
            factory: false,
        },
    )
    .expect_err("乱序 ack 必须报错");

    assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
    let message = err.to_string();
    assert!(
        message.contains("config"),
        "错误要点名 config 写:\n{message}"
    );
    assert!(message.contains("第 6 块"), "错误要指明第几块:\n{message}");
    // 立即终止:LED 写一帧都不发
    let sent = fake.sent();
    assert_eq!(
        sent.len(),
        2 + 1 + 6,
        "diff 读 2 + config start + 6 块后停止"
    );
    assert_ne!(sent.last().unwrap()[1], 0xe7, "LED start 不得发出");
}

/// 槽位:请求槽 2 时,读命令与两个写 start 帧的 cfgId 全部跟随。
#[test]
fn restore_addresses_the_requested_slot_in_every_frame() {
    let (target_config, target_led) = modified_target();

    let mut fake = FakeTransport::new();
    restore_script(&mut fake, &golden_config_blob(), &factory_led_blob());

    run_config_restore(
        &mut fake,
        &RestoreRequest {
            dump: dump_of(&target_config, &target_led, 0),
            slot: 2,
            yes: true,
            factory: false,
        },
    )
    .expect("槽 2 的写事务同样成立");

    let sent = fake.sent();
    assert_eq!(sent[0][2], 2, "05 EB 的 cfgId");
    assert_eq!(sent[1][2], 2, "05 E5 的 cfgId");
    assert_eq!(sent[2][4], 2, "05 EA 帧的 cfgId(第 5 字节)");
    assert_eq!(sent[82][2], 2, "05 E7 帧的 cfgId(第 3 字节)");
}

// ---------------------------------------------------------------------------
// 工单 12:门禁与往返。--yes 是 config 写的确认门;无差异不写;
// 布局冲突硬拒绝;dump → restore → 再 dump 字节一致(验收 4 的
// 接缝侧:FakeTransport 脚本化应答,写帧与读回都走真实路径)。
// ---------------------------------------------------------------------------

/// 无 --yes:只做 diff 读(2 条命令),一个写帧都不发,输出明说。
#[test]
fn restore_without_yes_shows_the_diff_but_writes_nothing() {
    let (target_config, target_led) = modified_target();

    let mut fake = FakeTransport::new();
    fake.react(235, parcel_frames(&golden_config_blob(), 235, 0));
    fake.react(229, parcel_frames(&factory_led_blob(), 229, 0));

    let output = run_config_restore(
        &mut fake,
        &RestoreRequest {
            dump: dump_of(&target_config, &target_led, 0),
            slot: 0,
            yes: false,
            factory: false,
        },
    )
    .expect("无 --yes 是合法的 dry-run,不是错误");

    let sent = fake.sent();
    assert_eq!(
        sent,
        vec![
            encode_command_frame(235, &[0]).to_vec(),
            encode_command_frame(229, &[0]).to_vec(),
        ],
        "只允许 diff 读的两条命令,一个写帧都不发"
    );
    for expected in ["未写入", "--yes", "3 处"] {
        assert!(
            output.contains(expected),
            "输出缺少 {expected:?}:\n{output}"
        );
    }
}

/// 当前与备份一致(仅 dataVersion 不同):--yes 也不写。
#[test]
fn restore_of_the_identical_state_is_a_noop_even_with_yes() {
    let mut target = golden_config_blob();
    target[CONFIG_DATA_VERSION_OFFSET] ^= 0xff; // 仅 dataVersion 不同
    let target_led = factory_led_blob();

    let mut fake = FakeTransport::new();
    fake.react(235, parcel_frames(&golden_config_blob(), 235, 0));
    fake.react(229, parcel_frames(&factory_led_blob(), 229, 0));

    let output = run_config_restore(
        &mut fake,
        &RestoreRequest {
            dump: dump_of(&target, &target_led, 0),
            slot: 0,
            yes: true,
            factory: false,
        },
    )
    .expect("一致状态是合法的 no-op");

    assert_eq!(fake.sent().len(), 2, "只读不写");
    assert!(
        output.contains("无需写入"),
        "输出要说清没有写入的必要:\n{output}"
    );
}

/// 布局版本冲突(v3.0 设备 vs v3.1 备份):硬拒绝,--yes 不放行。
#[test]
fn layout_conflict_is_refused_even_with_yes() {
    let mut v31_target = vec![0xEEu8; 840];
    v31_target[..790].copy_from_slice(&golden_config_blob());

    let mut fake = FakeTransport::new();
    fake.react(235, parcel_frames(&golden_config_blob(), 235, 0));
    fake.react(229, parcel_frames(&factory_led_blob(), 229, 0));

    let err = run_config_restore(
        &mut fake,
        &RestoreRequest {
            dump: dump_of(&v31_target, &factory_led_blob(), 0),
            slot: 0,
            yes: true,
            factory: false,
        },
    )
    .expect_err("v3.1 备份写 v3.0 设备必须拒绝");

    assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
    assert!(err.to_string().contains("拒绝"), "{}", err.to_string());
    assert_eq!(fake.sent().len(), 2, "只读不写");
}

/// 验收 4:dump → restore → 再 dump,790B + 500B 逐字节一致。
/// 三段脚本:基线设备(有目标配置)dump 出备份;当前设备(旧配置)
/// restore 写入;同一设备再 dump,文件字节与第一次完全一致。
#[test]
fn dump_restore_dump_round_trip_is_byte_identical() {
    let (target_config, target_led) = modified_target();
    let current_config = golden_config_blob();
    let current_led = factory_led_blob();

    // 第一段:基线设备 dump 出备份文件(与 run_config_dump 的导出路径)
    let mut baseline = FakeTransport::new();
    dump_script(&mut baseline, &target_config, &target_led);
    let file1 = run_config_dump(&mut baseline, 0, 1_769_000_000)
        .expect("基线 dump 必须成功")
        .file_bytes;

    // 第二段:当前设备(旧配置)restore 该备份
    let parsed = parse_dump_file(&file1).expect("导出的文件必须能解析");
    let mut fake = FakeTransport::new();
    restore_script(&mut fake, &current_config, &current_led);
    run_config_restore(
        &mut fake,
        &RestoreRequest {
            dump: parsed,
            slot: 0,
            yes: true,
            factory: false,
        },
    )
    .expect("restore 写入必须成功");

    // 第三段:同一设备再 dump——设备状态已是目标(写后读回 B)
    dump_script(&mut fake, &target_config, &target_led);
    let file2 = run_config_dump(&mut fake, 0, 1_769_000_000)
        .expect("恢复后再 dump 必须成功")
        .file_bytes;

    assert_eq!(file1, file2, "往返后备份文件必须逐字节一致(790B + 500B)");
}

// ---------------------------------------------------------------------------
// 工单 12:保存到 flash(`05 50 02` 查随机 id → `05 50 03 <hi> <lo>`,
// id = 随机 id + 1,BE 主机侧约定;应答 r[5]==1 为成功,笔记 06 §4)。
// 危险分级:flash 保存 = 二次确认(第一道是写入时的 --yes)。
// ---------------------------------------------------------------------------

use apex4ctl::config::run_config_save;

/// `05 50 02 <slot>` 的应答:payload 回显 `[50, 02, hi, lo, cfg]` 在 r[3..]。
fn random_id_reply(hi: u8, lo: u8, slot: u8) -> Vec<u8> {
    let mut reply = [0u8; 32];
    reply[0] = 0x04;
    reply[3] = 0x50;
    reply[4] = 0x02;
    reply[5] = hi;
    reply[6] = lo;
    reply[7] = slot;
    reply.to_vec()
}

/// `05 50 03` 的应答:payload 回显 `[50, 03, ...]`,r[5]==1 成功。
fn save_reply(status: u8) -> Vec<u8> {
    let mut reply = [0u8; 32];
    reply[0] = 0x04;
    reply[3] = 0x50;
    reply[4] = 0x03;
    reply[5] = status;
    reply.to_vec()
}

/// 无 --yes:一个字节都不发,输出把"断电丢失"与"第二道确认"说清。
#[test]
fn save_without_yes_explains_the_power_loss_semantics_and_sends_nothing() {
    let mut fake = FakeTransport::new();

    let output = run_config_save(&mut fake, 0, false).expect("无 --yes 是合法 dry-run");

    assert!(fake.sent().is_empty(), "一个字节都不该发");
    for expected in ["断电", "丢失", "二次确认", "--yes"] {
        assert!(
            output.contains(expected),
            "输出缺少 {expected:?}:\n{output}"
        );
    }
}

/// 带 --yes:先 `05 50 02 <slot>` 查随机 id,再 `05 50 03 <hi> <lo>`
/// 保存,id = 随机 id + 1(BE 约定:0xabcd + 1 = 0xabce)。
#[test]
fn save_queries_the_random_id_then_saves_with_id_plus_one() {
    let mut fake = FakeTransport::new();
    fake.push_reply(random_id_reply(0xab, 0xcd, 0));
    fake.push_reply(save_reply(1));

    let output = run_config_save(&mut fake, 0, true).expect("成功保存");

    assert_eq!(
        fake.sent(),
        vec![
            encode_command_frame(0x50, &[0x02, 0]).to_vec(),
            encode_command_frame(0x50, &[0x03, 0xab, 0xce]).to_vec(),
        ],
        "查询帧 05 50 02 <slot>;保存帧 05 50 03 <hi> <lo> = 随机 id+1(BE)"
    );
    for expected in ["已保存", "flash", "断电"] {
        assert!(
            output.contains(expected),
            "输出缺少 {expected:?}:\n{output}"
        );
    }
}

/// id 进位:随机 id 0xffff + 1 = 0x0000(u16 回绕,纯主机侧算术)。
#[test]
fn save_id_plus_one_wraps_at_u16_boundary() {
    let mut fake = FakeTransport::new();
    fake.push_reply(random_id_reply(0xff, 0xff, 3));
    fake.push_reply(save_reply(1));

    run_config_save(&mut fake, 3, true).expect("回绕 id 同样保存成功");

    assert_eq!(
        fake.sent()[1],
        encode_command_frame(0x50, &[0x03, 0x00, 0x00]).to_vec()
    );
    assert_eq!(
        fake.sent()[0][3],
        3,
        "查询帧 05 50 02 <slot>,slot 在第 4 字节"
    );
}

/// 保存应答 r[5] != 1:失败要报错,不能当成功。
#[test]
fn save_failure_status_is_an_error() {
    let mut fake = FakeTransport::new();
    fake.push_reply(random_id_reply(0xab, 0xcd, 0));
    fake.push_reply(save_reply(0)); // r[5] = 0:失败

    let err = run_config_save(&mut fake, 0, true).expect_err("失败状态必须报错");

    assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
    assert!(err.to_string().contains("保存"), "{}", err.to_string());
}

// ---------------------------------------------------------------------------
// 工单 12:恢复出厂(基线回写)+ CLI 参数解析 + 帮助文案。
// k2 旧方言无设备端恢复出厂命令(笔记 06 §6):--factory 语义 =
// 把用户自备的出厂基线备份写回,写路径与普通 restore 完全一致。
// ---------------------------------------------------------------------------

use apex4ctl::config::{
    SaveArgs, config_usage, load_restore_file, parse_restore_args, parse_save_args,
};

fn argv(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

/// --factory --yes:写路径与普通 restore 一致,输出诚实声明
/// "无设备端恢复出厂命令,此为基线回写"。
#[test]
fn factory_restore_is_a_baseline_rewrite_and_says_so() {
    let (target_config, target_led) = modified_target();

    let mut fake = FakeTransport::new();
    restore_script(&mut fake, &golden_config_blob(), &factory_led_blob());

    let output = run_config_restore(
        &mut fake,
        &RestoreRequest {
            dump: dump_of(&target_config, &target_led, 0),
            slot: 0,
            yes: true,
            factory: true,
        },
    )
    .expect("基线回写的写路径与普通 restore 一致");

    // 与普通 restore 相同的帧序(133 帧,不因 --factory 加戏)
    assert_eq!(fake.sent().len(), 2 + 1 + 79 + 1 + 50);
    for expected in ["无设备端恢复出厂命令", "基线"] {
        assert!(
            output.contains(expected),
            "输出缺少 {expected:?}:\n{output}"
        );
    }
}

/// --factory 不带 --yes:不写,但基线语义仍要说明。
#[test]
fn factory_restore_without_yes_writes_nothing() {
    let (target_config, target_led) = modified_target();

    let mut fake = FakeTransport::new();
    fake.react(235, parcel_frames(&golden_config_blob(), 235, 0));
    fake.react(229, parcel_frames(&factory_led_blob(), 229, 0));

    let output = run_config_restore(
        &mut fake,
        &RestoreRequest {
            dump: dump_of(&target_config, &target_led, 0),
            slot: 0,
            yes: false,
            factory: true,
        },
    )
    .expect("dry-run 合法");

    assert_eq!(fake.sent().len(), 2, "只读不写");
    assert!(output.contains("基线"), "输出要说明基线语义:\n{output}");
    assert!(output.contains("--yes"), "要给出确认途径:\n{output}");
}

/// 参数解析:文件必需、--slot/--yes/--factory、错误人话。
#[test]
fn restore_args_parse_flags_and_file() {
    let args = parse_restore_args(&argv(&["backup.ap4dump"])).unwrap();
    assert_eq!(args.path, std::path::PathBuf::from("backup.ap4dump"));
    assert_eq!(args.slot, None);
    assert!(!args.yes && !args.factory);

    let args = parse_restore_args(&argv(&[
        "--factory",
        "baseline.ap4dump",
        "--yes",
        "--slot",
        "3",
    ]))
    .unwrap();
    assert!(args.factory && args.yes);
    assert_eq!(args.slot, Some(3));

    let cases: &[(&[&str], &str)] = &[
        (&[], "备份文件"),
        (&["--yes"], "备份文件"),
        (&["--slot"], "缺少参数值"),
        (&["b.ap4dump", "--slot", "8"], "0–7"),
        (&["b.ap4dump", "--slot", "x"], "整数"),
        (&["b.ap4dump", "--disco"], "未知选项"),
        // --factory 不带文件:基线语义的报错要点明先 dump 基线
        (&["--factory", "--yes"], "出厂基线"),
    ];
    for (arguments, fragment) in cases {
        let err =
            parse_restore_args(&argv(arguments)).expect_err(&format!("{arguments:?} 必须被拒绝"));
        assert!(
            err.contains(fragment),
            "{arguments:?} 的报错 {err:?} 应包含 {fragment:?}"
        );
    }
    // --factory 的缺文件报错要给出出路(先 config dump)
    let err = parse_restore_args(&argv(&["--factory"])).unwrap_err();
    assert!(err.contains("config dump"), "报错要指明先导出基线:{err}");
}

/// save 参数解析:--yes 门禁、--slot 0–7。
#[test]
fn save_args_parse_yes_and_slot() {
    let args = parse_save_args(&argv(&[])).unwrap();
    assert_eq!(
        args,
        SaveArgs {
            slot: 0,
            yes: false
        }
    );

    let args = parse_save_args(&argv(&["--slot", "2", "--yes"])).unwrap();
    assert_eq!(args, SaveArgs { slot: 2, yes: true });

    for (arguments, fragment) in [
        (&["--slot"][..], "缺少参数值"),
        (&["--slot", "8"], "0–7"),
        (&["--disco"], "未知选项"),
    ] {
        let err = parse_save_args(&argv(arguments)).expect_err("必须被拒绝");
        assert!(err.contains(fragment), "{err}");
    }
}

/// 文件装载:读盘 + 解析 + 槽位解析(缺省 = 备份头内槽);
/// --factory 的文件缺失要说清"无基线则无法恢复出厂"。
#[test]
fn load_restore_file_reads_parses_and_resolves_the_slot() {
    let config = golden_config_blob();
    let led = factory_led_blob();
    let dir = std::env::temp_dir().join(format!("apex4ctl-restore-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("backup.ap4dump");
    std::fs::write(&path, &handwritten_dump_file(&config, &led)).unwrap();

    // 缺省槽 = 备份头内槽(0)
    let request =
        load_restore_file(&parse_restore_args(&argv(&[path.to_str().unwrap()])).unwrap()).unwrap();
    assert_eq!(request.slot, 0);
    assert_eq!(request.dump.config_blob, config);
    assert!(!request.factory);

    // --slot 覆盖
    let request = load_restore_file(
        &parse_restore_args(&argv(&[path.to_str().unwrap(), "--slot", "1"])).unwrap(),
    )
    .unwrap();
    assert_eq!(request.slot, 1);

    // 文件缺失 + factory:报错点名出厂基线与导出方法
    let missing = dir.join("nope.ap4dump");
    let err = load_restore_file(
        &parse_restore_args(&argv(&["--factory", missing.to_str().unwrap()])).unwrap(),
    )
    .unwrap_err();
    assert!(err.contains("出厂基线"), "{err}");
    assert!(err.contains("config dump"), "{err}");

    // 文件缺失 + 普通 restore:报错点名读取失败
    let err = load_restore_file(&parse_restore_args(&argv(&[missing.to_str().unwrap()])).unwrap())
        .unwrap_err();
    assert!(err.contains("读取"), "{err}");

    // 损坏文件:解析错误原样上抛
    let bad = dir.join("bad.ap4dump");
    std::fs::write(&bad, vec![0u8; 64]).unwrap(); // 够长但 magic 不对
    let err = load_restore_file(&parse_restore_args(&argv(&[bad.to_str().unwrap()])).unwrap())
        .unwrap_err();
    assert!(err.contains("APX4DUMP"), "{err}");
    std::fs::remove_dir_all(&dir).ok();
}

/// `apex4ctl config --help`:restore/save/--factory 的用法与危险分级
/// (config 写 = 需确认;flash 保存 = 二次确认;断电丢失)。
#[test]
fn config_usage_documents_restore_save_and_danger_levels() {
    let usage = config_usage();
    for expected in [
        "restore",
        "--yes",
        "diff",
        "save",
        "二次确认",
        "断电",
        "--factory",
        "基线",
        "无设备端恢复出厂命令",
    ] {
        assert!(usage.contains(expected), "帮助缺少 {expected:?}:\n{usage}");
    }
}
