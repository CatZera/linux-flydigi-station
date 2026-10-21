//! 协议编解码接缝 —— config 790B blob 宏区(offset 230..768)的金样本测试。
//!
//! 事实来源:笔记 06 §3.2 与 mac 项目 `docs/protocol.md` §4(同一逐字表,
//! 在 Apex 4 出厂 profile 上验证):
//!
//! ```text
//! [count u8][偏移表 5 × u8(4 字节单位,相对头部之后)]   ← 头部 6 字节
//! 逐宏:{key, actionCount u16 LE, enable(0 none/1 once/2 press/3 click),
//!        N × (t u16 LE 累计 ×10ms, key, event 0 松/1 按)}
//! ```
//!
//! 上限(SS4 常量):宏数 ≤ `MAX_HONG_NUMS` 5、每宏 ≤ 64 步。参考实现
//! FlydigiKit `GamepadConfig.decodeMacros/encodeMacros`:最后一个宏的
//! 结束 = 宏区末尾;编码时整区 538B 以 0xFF 填充后写头部+宏体。
//! 期望值全部为手写的独立字面量,不用与实现相同的方式重算。

use lfd_station_protocol::keymap::KeyId;
use lfd_station_protocol::macros::{MacroEnable, MacroEvent, MacroTable};

/// 宏区在 config blob 内的偏移(布局事实:笔记 06 §3.2)。
const MACRO_REGION_OFFSET: usize = 230;

/// 宏区总长(230..768)。
const MACRO_REGION_LEN: usize = 538;

/// 构造一份 790B 合成 blob:未建模字节填 0xA5(后续往返测试用它证明
/// "其余字节逐字节保留"),宏区整区由调用方给定字节覆写。
fn synthetic_blob(region: &[u8]) -> Vec<u8> {
    assert!(region.len() <= MACRO_REGION_LEN, "测试构造:宏区最长 538 字节");
    let mut blob = vec![0xa5u8; 790];
    blob[0] = 0x00; // protoVersion LE = 0x0300("3.0")
    blob[1] = 0x03;
    blob[MACRO_REGION_OFFSET..MACRO_REGION_OFFSET + region.len()].copy_from_slice(region);
    blob
}

/// 键名速查(键表在工单 01:名字表以 SS4 ControllerKey 为准)。
fn key(id: u8) -> KeyId {
    KeyId::from_index(id).unwrap_or_else(|| panic!("id {id} 必须是合法键"))
}

// ---------------------------------------------------------------------------
// 解析:文档实测形态"4 步宏在 M1 上往返"(protocol.md §4)。
// ---------------------------------------------------------------------------

/// 金样本:一个 M1 上的 4 步宏(按 0.5 秒出招节奏手写 wire 字节):
/// 头部 count=1、偏移表 00(宏 0 从头部之后 0 单位处开始);
/// 宏体 key=0x12(M1)、actionCount=4(LE)、enable=2(press);
/// 动作 t 为累计 ×10ms:0 拍 A、10 拍(100ms)松 A、20 拍(200ms)
/// 按 B、30 拍(300ms)松 B。
#[test]
fn parses_the_documented_four_action_macro_on_m1() {
    let region: &[u8] = &[
        0x01, 0x00, 0x00, 0x00, 0x00, 0x00, // count=1,偏移表
        0x12, 0x04, 0x00, 0x02, // M1, actionCount=4 LE, enable=press
        0x00, 0x00, 0x04, 0x01, // t=0(0ms)  A 按
        0x0a, 0x00, 0x04, 0x00, // t=10(100ms)A 松
        0x14, 0x00, 0x05, 0x01, // t=20(200ms)B 按
        0x1e, 0x00, 0x05, 0x00, // t=30(300ms)B 松
    ];
    let table = MacroTable::parse(&synthetic_blob(region)).expect("文档实测形态必须解析成功");

    let macros = table.macros();
    assert_eq!(macros.len(), 1, "count=1 → 一个宏");
    let m = &macros[0];
    assert_eq!(m.key, key(18), "绑定键 M1(id 18)");
    assert_eq!(m.enable, MacroEnable::Press);
    // 时间线:t 是累计 ×10ms,领域视图直接给毫秒时间点。
    let expected: &[(u32, u8, MacroEvent)] = &[
        (0, 4, MacroEvent::Press),
        (100, 4, MacroEvent::Release),
        (200, 5, MacroEvent::Press),
        (300, 5, MacroEvent::Release),
    ];
    assert_eq!(m.actions.len(), expected.len());
    for (action, &(t_ms, key_id, event)) in m.actions.iter().zip(expected) {
        assert_eq!(action.t_ms, t_ms, "累计时间点(毫秒)");
        assert_eq!(action.key, key(key_id));
        assert_eq!(action.event, event);
    }
}

/// 偏移表语义:第 i 项 = 宏 i 的起点(4 字节单位,相对头部之后),
/// 最后一个宏的结束固定为宏区末尾。金样本:两个宏——M1 上 4 步
/// (5 单位),偏移表第 2 项 = 05 指向 M2 的 1 步宏。
#[test]
fn offset_table_chains_multiple_macros() {
    let region: &[u8] = &[
        0x02, 0x00, 0x05, 0x00, 0x00, 0x00, // count=2,宏0 从 0 单位、宏1 从 5 单位
        0x12, 0x04, 0x00, 0x02, // M1:4 步(占 1+4=5 单位)
        0x00, 0x00, 0x04, 0x01,
        0x0a, 0x00, 0x04, 0x00,
        0x14, 0x00, 0x05, 0x01,
        0x1e, 0x00, 0x05, 0x00,
        0x13, 0x01, 0x00, 0x03, // M2:1 步,enable=click
        0x00, 0x00, 0x0c, 0x01, // t=0(0ms)L2 按
    ];
    let table = MacroTable::parse(&synthetic_blob(region)).expect("偏移链形态必须解析成功");

    let macros = table.macros();
    assert_eq!(macros.len(), 2);
    assert_eq!(macros[0].key, key(18), "第一个宏绑定 M1");
    assert_eq!(macros[0].actions.len(), 4);
    let m2 = &macros[1];
    assert_eq!(m2.key, key(19), "第二个宏绑定 M2");
    assert_eq!(m2.enable, MacroEnable::Click);
    assert_eq!(m2.actions.len(), 1);
    assert_eq!(m2.actions[0].t_ms, 0);
    assert_eq!(m2.actions[0].key, key(12), "L2");
    assert_eq!(m2.actions[0].event, MacroEvent::Press);
}

/// 解析 → 不编辑 → 序列化 == 原字节(含 0xA5 未建模填充;宏区后部
/// 的 0xFF 填充原样保留)。
#[test]
fn round_trip_without_edits_is_byte_identical() {
    let region: &[u8] = &[
        0x01, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x12, 0x04, 0x00, 0x02,
        0x00, 0x00, 0x04, 0x01,
        0x0a, 0x00, 0x04, 0x00,
        0x14, 0x00, 0x05, 0x01,
        0x1e, 0x00, 0x05, 0x00,
    ];
    let blob = synthetic_blob(region);
    let table = MacroTable::parse(&blob).unwrap();
    assert_eq!(table.to_blob(), blob, "不编辑必须逐字节一致");
}

// ---------------------------------------------------------------------------
// 真实出厂基线回归:fixtures/factory-config-v30.bin(v3.0,790 B)。
// 对该 blob 宏区的人读:offset 230 处 count=00、其后 5 字节偏移表
// 全 00,再往后整区 0xFF —— 即"没有宏"(与参考实现 encodeMacros([])
// 的输出形态一致)。
// ---------------------------------------------------------------------------

use std::fs;

/// 出厂基线的宏区如实断言:count=0 → 空宏表;不编辑往返逐字节一致。
#[test]
fn factory_baseline_macro_region_is_empty_and_round_trips() {
    let blob = fs::read("tests/fixtures/factory-config-v30.bin").expect("fixture 必须存在");
    assert_eq!(blob.len(), 790);
    assert_eq!(blob[MACRO_REGION_OFFSET], 0x00, "出厂宏区 count = 0");

    let table = MacroTable::parse(&blob).expect("出厂基线必须解析成功");
    assert!(
        table.macros().is_empty(),
        "count=0 → 没有宏,不做任何猜测"
    );
    assert_eq!(table.to_blob(), blob, "不编辑必须逐字节一致");
}
