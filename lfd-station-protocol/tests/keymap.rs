//! 协议编解码接缝 —— config 790B blob 键表区(offset 13..108)的金样本测试。
//!
//! 事实来源:笔记 06 §3.1(键表逐字表:32 × (target, turboEnable,
//! turboFreq),index = ControllerKey id 0..31;target 0xFF 或自 id =
//! identity、0x20 = 宏、0xFE = 键鼠、其他 = 重映射;turboFreq > 0 →
//! turbo,enable 0 关/1 press/2 click)与 mac 项目 `docs/protocol.md` §4
//! (同一表 + SS4 ControllerKey 枚举上下文)。期望值全部为独立字面量,
//! 不用与实现相同的方式重算。

use lfd_station_protocol::keymap::KeyId;

/// 键序与名字以 SS4 ControllerKey 0..31 为准(工单 01 的名字表)。
/// 抽查关键锚点:id ↔ 名字逐字对上;名字考证不出的 id(26/29/30/31,
/// SS4 枚举跳过)用 key<N> 占位,不猜。
#[test]
fn key_ids_have_the_documented_names() {
    let cases: &[(u8, &str)] = &[
        (0, "上"),
        (1, "右"),
        (2, "下"),
        (3, "左"),
        (4, "A"),
        (5, "B"),
        (6, "Select"),
        (7, "X"),
        (8, "Y"),
        (9, "Start"),
        (10, "L1"),
        (11, "R1"),
        (12, "L2"),
        (13, "R2"),
        (14, "L3"),
        (15, "R3"),
        (16, "C"),
        (17, "Z"),
        (18, "M1"),
        (19, "M2"),
        (20, "M3"),
        (21, "M4"),
        (22, "M5"),
        (23, "M6"),
        (24, "Fn"),
        (25, "Turbo"),
        // SS4 ControllerKey 枚举从 25 跳到 27:26 无名,占位
        (26, "key26"),
        (27, "PS"),
        (28, "Back"),
        // 29/30/31 同样无 SS4 名字,占位
        (29, "key29"),
        (30, "key30"),
        (31, "key31"),
    ];
    for &(id, name) in cases {
        let key = KeyId::from_index(id).unwrap_or_else(|| panic!("id {id} 必须是合法键"));
        assert_eq!(key.name(), name, "id {id} 的人话名");
        assert_eq!(key.index(), id, "index 往返");
    }
}

/// 32 之外(≥32)不是物理键:id 空间越界返回 None,不 panic。
#[test]
fn key_id_out_of_range_is_none() {
    assert!(KeyId::from_index(32).is_none());
    assert!(KeyId::from_index(0xFF).is_none());
    assert!(KeyId::from_index(0).is_some(), "0(上)合法");
}

/// 名字 → id 反查与 id → 名字互为逆映射;全部 32 个名字两两不同
/// (名字撞车会让反查歧义)。
#[test]
fn names_lookup_round_trips_and_are_unique() {
    let mut seen: Vec<&str> = Vec::new();
    for id in 0..32u8 {
        let key = KeyId::from_index(id).expect("0..32 全部是合法键");
        let name = key.name();
        assert!(
            !seen.contains(&name),
            "名字 {name} 重复(见于 id {id} 与更早的 id)"
        );
        seen.push(name);
        let back = KeyId::from_name(name).unwrap_or_else(|| panic!("名字 {name} 必须能反查"));
        assert_eq!(back, key, "反查 {name} 应回到 id {id}");
    }
    assert_eq!(seen.len(), 32);
}

/// 未知名字返回 None(CLI 前置报错的依据),不 panic。
#[test]
fn unknown_name_is_none() {
    assert!(KeyId::from_name("LB").is_none(), "表里是 L1,不是 LB");
    assert!(KeyId::from_name("Home").is_none(), "表里是 PS,不是 Home");
    assert!(KeyId::from_name("不存在").is_none());
    assert!(KeyId::from_name("").is_none());
}
