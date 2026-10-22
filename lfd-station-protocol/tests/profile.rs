//! 协议编解码接缝 —— config 790B blob 槽位标题(offset 770..789)与
//! 激活槽切换/查询帧的金样本测试。
//!
//! 事实来源:mac 项目 `docs/protocol.md` §3 命令表(Current config slot /
//! Switch active config 行)与 §5 布局表 `770..789 20 title, UTF-16LE`、
//! 笔记 06 §3.2/§4。期望值全部为手写的独立字面量(码点逐个查表换算,
//! 不用与实现相同的方式重算)。

use lfd_station_protocol::profile::{
    ProfileBlob, ProfileError, ProfileTitle, TITLE_END, TITLE_LEN, TITLE_MAX_CODE_UNITS,
    TITLE_OFFSET,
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
