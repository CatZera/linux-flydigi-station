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
