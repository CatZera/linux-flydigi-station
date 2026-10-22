//! 协议编解码接缝 —— config 790B blob 槽位标题(offset 770..789)与
//! 激活槽切换/查询帧的金样本测试。
//!
//! 事实来源:mac 项目 `docs/protocol.md` §3 命令表(Current config slot /
//! Switch active config 行)与 §5 布局表 `770..789 20 title, UTF-16LE`、
//! 笔记 06 §3.2/§4。期望值全部为手写的独立字面量(码点逐个查表换算,
//! 不用与实现相同的方式重算)。

use lfd_station_protocol::profile::{ProfileTitle, TITLE_END, TITLE_LEN, TITLE_OFFSET};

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
