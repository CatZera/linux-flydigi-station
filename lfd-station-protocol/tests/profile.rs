//! 协议编解码接缝 —— config 790B blob 槽位标题(offset 770..789)与
//! 激活槽切换/查询帧的金样本测试。
//!
//! 事实来源:mac 项目 `docs/protocol.md` §3 命令表(Current config slot /
//! Switch active config 行)与 §5 布局表 `770..789 20 title, UTF-16LE`、
//! 笔记 06 §3.2/§4。期望值全部为手写的独立字面量(码点逐个查表换算,
//! 不用与实现相同的方式重算)。

use lfd_station_protocol::command::COMMAND_FRAME_LEN;
use lfd_station_protocol::profile::{
    ACTIVE_SLOT_ECHO, ProfileBlob, ProfileError, ProfileTitle, TITLE_END, TITLE_LEN,
    TITLE_MAX_CODE_UNITS, TITLE_OFFSET, encode_query_active, encode_switch_slot, is_switch_ack,
    parse_active_slot,
};

/// 构造一份 790B 合成 blob:未建模字节填 0xA5(后续往返测试用它证明
/// "其余字节逐字节保留"),标题区由调用方给定字节覆写。
fn synthetic_blob(title: &[u8]) -> Vec<u8> {
    assert!(title.len() <= TITLE_LEN, "测试构造:标题区最长 20 字节");
    let mut blob = vec![0xa5u8; TITLE_END];
    blob[TITLE_OFFSET..TITLE_OFFSET + title.len()].copy_from_slice(title);
    blob
}

// ---------------------------------------------------------------------------
// 解码:标题是 offset 770..789 的 20 字节 UTF-16LE(≤10 个 UCS-2 码元,
// 尾部零填充)。金样本码点逐个手查:
//   F=U+0046  P=U+0050  S=U+0053
//   常=U+5E38  规=U+89C4  游=U+6E38  戏=U+620F  配=U+914D  置=U+7F6E
// ---------------------------------------------------------------------------

/// 金样本:ASCII 标题 "FPS"——3 个码元占 6 字节,后 14 字节零填充
/// (出厂手柄的空白槽就是这种全零尾)。
#[test]
fn decodes_ascii_title_with_zero_padding() {
    let title: &[u8] = &[
        0x46, 0x00, // F
        0x50, 0x00, // P
        0x53, 0x00, // S
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    ];
    assert_eq!(
        ProfileTitle::decode(&synthetic_blob(title)).as_deref(),
        Some("FPS")
    );
}

/// 金样本:出厂默认标题 "常规游戏配置"(protocol.md §5 实测样本,
/// 6 个汉字 = 6 码元,12 字节 + 8 字节零填充)。
#[test]
fn decodes_the_documented_factory_chinese_title() {
    let title: &[u8] = &[
        0x38, 0x5e, // 常 U+5E38
        0xc4, 0x89, // 规 U+89C4
        0x38, 0x6e, // 游 U+6E38
        0x0f, 0x62, // 戏 U+620F
        0x4d, 0x91, // 配 U+914D
        0x6e, 0x7f, // 置 U+7F6E
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    ];
    assert_eq!(
        ProfileTitle::decode(&synthetic_blob(title)).as_deref(),
        Some("常规游戏配置")
    );
}

/// 全零标题区 = 空标题(尾部零填充剥掉后一无所有),不是错误。
#[test]
fn decodes_an_all_zero_title_as_empty_string() {
    assert_eq!(
        ProfileTitle::decode(&synthetic_blob(&[0x00; TITLE_LEN])).as_deref(),
        Some("")
    );
}

/// 标题区里的孤立代理对(畸形 UTF-16)不是合法标题:返回 `None`,
/// 不猜语义、不做有损替换。
#[test]
fn decodes_a_lone_surrogate_as_none() {
    let title: &[u8] = &[
        0x00, 0xd8, // 孤立高代理 U+D800(没有配对的低代理)
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00,
    ];
    assert_eq!(ProfileTitle::decode(&synthetic_blob(title)), None);
}

/// blob 短于标题区末尾(790)时无从谈标题:返回 `None`。
#[test]
fn decodes_a_blob_shorter_than_the_title_region_as_none() {
    let mut blob = synthetic_blob(&[0x00; TITLE_LEN]);
    blob.truncate(TITLE_END - 1);
    assert_eq!(ProfileTitle::decode(&blob), None);
}

// ---------------------------------------------------------------------------
// 编码:名字 → 20 字节 UTF-16LE(尾部零填充)。拒绝只发生在改动任何
// 字节之前(超长 → 人话错误,不截断、不猜)。
// ---------------------------------------------------------------------------

/// 金样本:恰好 10 个 ASCII 码元占满 20 字节,无零填充余量。
#[test]
fn encodes_a_ten_unit_title_that_fills_the_region() {
    let encoded = ProfileTitle::encode("ABCDEFGHIJ").expect("10 码元必须编过");
    let expected: [u8; TITLE_LEN] = [
        0x41, 0x00, 0x42, 0x00, 0x43, 0x00, 0x44, 0x00, 0x45, 0x00, //
        0x46, 0x00, 0x47, 0x00, 0x48, 0x00, 0x49, 0x00, 0x4a, 0x00,
    ];
    assert_eq!(encoded, expected);
}

/// 11 个码元装不进 10 码元的标题区:拒绝并给出人话错误(带实际码元数),
/// 不静默截断。
#[test]
fn rejects_an_eleven_unit_title_with_a_human_message() {
    let err = ProfileTitle::encode("ABCDEFGHIJK").expect_err("11 码元必须拒绝");
    assert_eq!(
        err,
        ProfileError::TitleTooLong {
            code_units: 11,
            max: TITLE_MAX_CODE_UNITS,
        }
    );
    let msg = err.to_string();
    assert!(msg.contains("11"), "错误信息带实际码元数:{msg}");
    assert!(msg.contains("10"), "错误信息带上限:{msg}");
}

/// 增补平面字符(emoji,🎮 = U+1F3AE)是一对代理码元,占 2 个名额:
/// 5 个 emoji 恰好 10 码元编过,6 个(12 码元)拒绝。
#[test]
fn counts_astral_characters_as_two_code_units_each() {
    let five = ProfileTitle::encode("🎮🎮🎮🎮🎮").expect("5 × 2 = 10 码元必须编过");
    // 手算代理对:U+1F3AE → 高代理 U+D83C、低代理 U+DFAE。
    let expected_head: [u8; 4] = [0x3c, 0xd8, 0xae, 0xdf];
    assert_eq!(&five[..4], &expected_head, "首字符的代理对字节");

    let err = ProfileTitle::encode("🎮🎮🎮🎮🎮🎮").expect_err("6 × 2 = 12 码元必须拒绝");
    assert_eq!(
        err,
        ProfileError::TitleTooLong {
            code_units: 12,
            max: TITLE_MAX_CODE_UNITS,
        }
    );
}

/// 编码→解码往返:短标题零填充补尾,decode 剥尾后原样取回。
#[test]
fn round_trips_a_short_title_through_encode_and_decode() {
    let encoded = ProfileTitle::encode("赛车").expect("2 码元必须编过");
    assert_eq!(
        ProfileTitle::decode(&synthetic_blob(&encoded)).as_deref(),
        Some("赛车")
    );
}

/// 金样本(截断边界):恰好 10 个码元占满 20 字节、**没有任何零填充尾**
/// 的标题区也要原样解出——剥尾逻辑找的是"最后一个非零码元",不依赖
/// 存在填充;同一边界上编码→解码往返逐字取回。
#[test]
fn decodes_and_round_trips_a_full_region_without_zero_padding() {
    // 手写 10 个码元 "ABCDEFGHIJ"(U+0041..U+004A),末码元非零。
    let mut title = [0u8; TITLE_LEN];
    for (i, unit) in title.chunks_exact_mut(2).enumerate() {
        unit.copy_from_slice(&(0x41 + i as u16).to_le_bytes());
    }
    assert_eq!(
        ProfileTitle::decode(&synthetic_blob(&title)).as_deref(),
        Some("ABCDEFGHIJ")
    );

    let encoded = ProfileTitle::encode("ABCDEFGHIJ").expect("10 码元必须编过");
    assert_eq!(
        ProfileTitle::decode(&synthetic_blob(&encoded)).as_deref(),
        Some("ABCDEFGHIJ")
    );
}

// ---------------------------------------------------------------------------
// ProfileBlob 视角:持整份 blob,写标题只重写 770..789 这 20 字节,
// 其余字节(含未建模区)逐字节保留——照 keymap/macros 模块的纪律。
// ---------------------------------------------------------------------------

/// 改标题只动标题区:其余 770 字节逐字节保留(0xA5 填充作证)。
#[test]
fn write_title_preserves_every_byte_outside_the_title_region() {
    let mut profile = ProfileBlob::parse(&synthetic_blob(&[0x00; TITLE_LEN]))
        .expect("790B 合成 blob 必须解析成功");
    profile.write_title("FPS").expect("3 码元必须写进");

    let after = profile.to_blob();
    // 标题区:FPS + 零填充。
    assert_eq!(
        &after[TITLE_OFFSET..TITLE_OFFSET + 6],
        &[0x46, 0x00, 0x50, 0x00, 0x53, 0x00]
    );
    assert_eq!(
        &after[TITLE_OFFSET + 6..TITLE_OFFSET + TITLE_LEN],
        &[0u8; 14]
    );
    // 其余字节:全部还是 0xA5(前 770 字节 + 标题区之后没有字节,790 封顶)。
    assert_eq!(&after[..TITLE_OFFSET], &vec![0xa5u8; TITLE_OFFSET][..]);
}

/// 读改往返:write_title 写进去的名字,read_title 原样取回。
#[test]
fn read_title_returns_what_was_written() {
    let mut profile = ProfileBlob::parse(&synthetic_blob(&[0x00; TITLE_LEN]))
        .expect("790B 合成 blob 必须解析成功");
    profile.write_title("枪战").expect("2 码元必须写进");
    assert_eq!(profile.read_title().as_deref(), Some("枪战"));
}

/// 写入超长标题在改动任何字节**之前**拒绝:blob 原封不动。
#[test]
fn write_title_rejects_before_touching_any_byte() {
    let original = synthetic_blob(&[0x00; TITLE_LEN]);
    let mut profile = ProfileBlob::parse(&original).expect("790B 合成 blob 必须解析成功");
    let err = profile
        .write_title("ABCDEFGHIJK")
        .expect_err("11 码元必须拒绝");
    assert!(matches!(err, ProfileError::TitleTooLong { .. }));
    assert_eq!(profile.to_blob(), original, "拒绝后 blob 逐字节原样");
}

/// 短于 790 的 blob 没有 ProfileBlob 视角:构造期人话报错。
#[test]
fn parse_rejects_a_blob_shorter_than_the_title_region() {
    let short = vec![0u8; TITLE_END - 1];
    let err = ProfileBlob::parse(&short).expect_err("789B 必须拒绝");
    assert_eq!(err, ProfileError::BlobTooShort { len: TITLE_END - 1 });
    assert!(err.to_string().contains("789"), "错误信息带实际长度");
}

// ---------------------------------------------------------------------------
// 切换激活槽帧:`05 50 05 <slot>`(DInput;实测 0→1→0 验证过,
// protocol.md §3 "Switch active config" 行)。帧字节手算:
//   [0]=05 report id  [1]=50 flash 族命令  [2]=05 激活子命令  [3]=slot
//   其余零填充到 12 字节。ack:回显 50(flash 族 payload 回显在偏移 3,
//   同 `05 50 02` 实测形态 `[80, 2, …]` 在 r[3..],子命令随后)。
// ---------------------------------------------------------------------------

/// 金样本:槽 1 的切换帧逐字节(`05 50 05 01` + 8 字节零尾)。
#[test]
fn encodes_the_switch_frame_for_slot_1_byte_by_byte() {
    let frame = encode_switch_slot(1).expect("槽 1 合法");
    let expected: [u8; COMMAND_FRAME_LEN] = [
        0x05, 0x50, 0x05, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    ];
    assert_eq!(frame, expected);
}

/// 槽 0(手柄档)与槽 7(NS 档)是合法端点:帧里只有 slot 字节不同。
#[test]
fn encodes_switch_frames_for_both_endpoints_of_the_slot_range() {
    let zero = encode_switch_slot(0).expect("槽 0 合法");
    let seven = encode_switch_slot(7).expect("槽 7(NS 档)合法");
    assert_eq!(zero[3], 0x00);
    assert_eq!(seven[3], 0x07);
    for frame in [zero, seven] {
        assert_eq!(frame[0], 0x05);
        assert_eq!(frame[1], 0x50);
        assert_eq!(frame[2], 0x05);
        assert_eq!(&frame[4..], &[0u8; 8]);
    }
}

/// 槽号 > 7 一律前置拒绝(手柄只有 0–3 手柄档 + 4–7 NS 档),人话
/// 报错,不发任何帧。
#[test]
fn rejects_slot_numbers_above_seven_before_any_frame() {
    let err = encode_switch_slot(8).expect_err("槽 8 必须拒绝");
    assert_eq!(
        err,
        ProfileError::SlotOutOfRange { slot: 8 },
        "错误信息:{}",
        err
    );
    assert!(err.to_string().contains("8"), "错误信息带槽号");
}

/// ack 判别:flash 族 payload 回显在偏移 3——`r[3]=50 r[4]=05` 才是
/// 激活命令的 ack;子命令不符(如 03 = save 族)或普通输入帧都不算。
#[test]
fn discriminates_the_switch_ack_by_the_offset_three_payload_echo() {
    let mut ack = [0u8; 32];
    ack[0] = 0x04;
    ack[3] = 0x50;
    ack[4] = 0x05;
    assert!(is_switch_ack(&ack), "r[3]=50 r[4]=05 是激活 ack");

    let mut wrong_sub = ack;
    wrong_sub[4] = 0x03; // 50 03 = save 族,不是激活
    assert!(!is_switch_ack(&wrong_sub));

    let plain = PLAIN_INPUT_FRAME;
    assert!(!is_switch_ack(&plain), "普通输入帧不是 ack");
    assert!(!is_switch_ack(&ack[..31]), "短帧不是输入流帧");
}

/// 普通输入状态帧(`04 FE …`;byte 15 放一个不在回显集合里的值,
/// 形态照 tests/command.rs 的同名常量)。
const PLAIN_INPUT_FRAME: [u8; 32] = [
    0x04, 0xfe, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x1a,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
];

// ---------------------------------------------------------------------------
// 当前槽查询:`05 EB A0`(DInput;Apex 4 fw 6.8.3.6 实机抓包形态:
// `04 ff f0 aa ac <slot> a0 <ns_slot> ...`, `r[3]=AA r[4]=AC r[5]=slot`,
// `r[15]=0x00`,证实 SS4 反编译形态为真)。**游标语义:仅在一连串槽读之前可信**。
// ---------------------------------------------------------------------------

/// 金样本:查询帧逐字节(`05 EB A0` + 9 字节零尾)。
#[test]
fn encodes_the_query_active_frame_byte_by_byte() {
    let frame = encode_query_active();
    let expected: [u8; COMMAND_FRAME_LEN] = [
        0x05, 0xeb, 0xa0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    ];
    assert_eq!(frame, expected);
}

/// 金样本:实机抓包应答 `04 ff f0 aa ac <slot> a0 04 ...`,槽号取 r[5]。
#[test]
fn parses_the_active_slot_from_the_documented_reply_layout() {
    let mut reply = [0u8; 32];
    reply[0] = 0x04; // 输入流 report id
    reply[1] = 0xff;
    reply[2] = 0xf0;
    reply[3] = ACTIVE_SLOT_ECHO[0]; // 0xAA
    reply[4] = ACTIVE_SLOT_ECHO[1]; // 0xAC
    reply[5] = 0x02;
    reply[6] = 0xa0;
    reply[7] = 0x04;
    reply[15] = 0x00;
    assert_eq!(parse_active_slot(&reply), Some(2));
}

/// 应答判别不松:非输入流帧、r[3]/r[4] 回显不符、旧推定形态、普通输入帧
/// 都返回 `None`(调用方按降级未知处理)。
#[test]
fn rejects_replies_that_do_not_match_the_documented_layout() {
    let mut reply = [0u8; 32];
    reply[0] = 0x04;
    reply[1] = 0xff;
    reply[2] = 0xf0;
    reply[3] = 0xaa;
    reply[4] = 0xac;
    reply[5] = 0x02;
    reply[6] = 0xa0;
    reply[7] = 0x04;

    let mut wrong_prefix = reply;
    wrong_prefix[3] = 0xab;
    assert_eq!(parse_active_slot(&wrong_prefix), None);

    let mut wrong_sub = reply;
    wrong_sub[4] = 0xad;
    assert_eq!(parse_active_slot(&wrong_sub), None);

    let mut old_guess = [0u8; 32];
    old_guess[0] = 0x04;
    old_guess[1] = 0xeb;
    old_guess[2] = 0xa0;
    old_guess[3] = 0x02;
    assert_eq!(parse_active_slot(&old_guess), None, "旧推定形态不再匹配");

    assert_eq!(parse_active_slot(&PLAIN_INPUT_FRAME), None, "普通输入帧");
    assert_eq!(parse_active_slot(&reply[..31]), None, "短帧");
}
