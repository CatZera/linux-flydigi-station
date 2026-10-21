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
