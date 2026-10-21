//! 协议编解码接缝 —— config 790B blob 键表区(offset 13..108)的金样本测试。
//!
//! 事实来源:笔记 06 §3.1(键表逐字表:32 × (target, turboEnable,
//! turboFreq),index = ControllerKey id 0..31;target 0xFF 或自 id =
//! identity、0x20 = 宏、0xFE = 键鼠、其他 = 重映射;turboFreq > 0 →
//! turbo,enable 0 关/1 press/2 click)与 mac 项目 `docs/protocol.md` §4
//! (同一表 + SS4 ControllerKey 枚举上下文)。期望值全部为独立字面量,
//! 不用与实现相同的方式重算。

use lfd_station_protocol::keymap::KeyId;

/// 键表区在 config blob 内的偏移(13)与总长(32 × 3 = 96)。
/// 布局事实(笔记 06 §3.1):行 i 占 blob[13 + i*3 .. 13 + i*3 + 3]。
const KEY_TABLE_OFFSET: usize = 13;
const KEY_TABLE_LEN: usize = 96;

/// 构造一份 790B 合成 blob:未建模字节填 0xA5(后续往返测试用它证明
/// "其余字节逐字节保留"),键表行默认 identity(FF 00 00),再按调用方
/// 给的字节覆写。
fn synthetic_blob(rows: &[(usize, [u8; 3])]) -> Vec<u8> {
    let mut blob = vec![0xa5u8; 790];
    blob[0] = 0x00; // protoVersion LE = 0x0300("3.0")
    blob[1] = 0x03;
    for row in 0..32 {
        let o = KEY_TABLE_OFFSET + row * 3;
        blob[o..o + 3].copy_from_slice(&[0xff, 0x00, 0x00]);
    }
    for &(row, bytes) in rows {
        let o = KEY_TABLE_OFFSET + row * 3;
        blob[o..o + 3].copy_from_slice(&bytes);
    }
    blob
}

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

// ---------------------------------------------------------------------------
// 键表区解析:target 五种语义(identity 两种写法/remap/宏/键鼠)+ turbo。
// ---------------------------------------------------------------------------

use lfd_station_protocol::keymap::{KeyTable, KeyTarget, TurboEnable};

/// 布局文档的行语义逐条钉死:期望值是手写的独立领域字面量。
/// 行字节参考真实出厂 blob 的形态(identity 行 enable 字节可以是 01、
/// freq 0——decode 不丢弃,原样进领域视图)。
#[test]
fn parses_the_five_target_semantics_and_turbo() {
    let blob = synthetic_blob(&[
        (0, [0xff, 0x01, 0x00]),  // 上:0xFF = identity
        (4, [0x04, 0x00, 0x00]),  // A:自身 id(4)= identity 的另一种写法
        (16, [0x0e, 0x01, 0x00]), // C:重映射到 id 14(L3,摇杆左点击)
        (18, [0x20, 0x00, 0x00]), // M1:0x20 = 宏
        (22, [0xfe, 0x00, 0x00]), // M5:0xFE = 键鼠
        (25, [0x0c, 0x01, 0x0f]), // Turbo 键:重映射到 L2 + press 连发 15
        (27, [0x1a, 0x02, 0x08]), // PS:重映射到 key26 + click 连发 8
    ]);
    let table = KeyTable::parse(&blob).expect("合法键表必须解析成功");

    let up = KeyId::from_index(0).unwrap();
    assert_eq!(table.row(up).target, KeyTarget::Identity);
    assert_eq!(table.row(up).turbo_enable, TurboEnable::Press);
    assert_eq!(
        table.row(up).turbo_freq,
        0,
        "freq 0 = 无连发,enable 字节保留"
    );

    let a = KeyId::from_index(4).unwrap();
    assert_eq!(
        table.row(a).target,
        KeyTarget::Identity,
        "target = 自身 id 也解为 identity"
    );

    let c = KeyId::from_index(16).unwrap();
    assert_eq!(
        table.row(c).target,
        KeyTarget::Remap(KeyId::from_index(14).unwrap())
    );

    let m1 = KeyId::from_index(18).unwrap();
    assert_eq!(table.row(m1).target, KeyTarget::Macro);

    let m5 = KeyId::from_index(22).unwrap();
    assert_eq!(table.row(m5).target, KeyTarget::KeyboardMouse);

    let turbo = KeyId::from_index(25).unwrap();
    let row = table.row(turbo);
    assert_eq!(row.target, KeyTarget::Remap(KeyId::from_index(12).unwrap()));
    assert_eq!(row.turbo_enable, TurboEnable::Press);
    assert_eq!(row.turbo_freq, 15);
    assert!(row.is_turbo_active(), "freq>0 且 enable=press → 连发激活");

    let ps = KeyId::from_index(27).unwrap();
    assert_eq!(
        table.row(ps).target,
        KeyTarget::Remap(KeyId::from_index(26).unwrap()),
        "重映射到无名字键也是合法 target(占位名 key26)"
    );
    assert_eq!(table.row(ps).turbo_enable, TurboEnable::Click);
}

/// 连发激活判据是"freq > 0 **且** enable > 0"(spec 措辞):enable 关
/// 或 freq 0 都不算激活。
#[test]
fn turbo_active_requires_both_enable_and_freq() {
    let blob = synthetic_blob(&[
        (0, [0xff, 0x01, 0x00]), // freq 0:不激活
        (1, [0x01, 0x00, 0x0c]), // enable 关:不激活
        (2, [0x02, 0x02, 0x01]), // click + freq 1:激活
    ]);
    let table = KeyTable::parse(&blob).unwrap();
    let key = |i: u8| KeyId::from_index(i).unwrap();
    assert!(!table.row(key(0)).is_turbo_active());
    assert!(!table.row(key(1)).is_turbo_active());
    assert!(table.row(key(2)).is_turbo_active());
}

/// 布局越界:blob 短于键表区末尾(13 + 96 = 109)返回结构化错误,
/// 不 panic。
#[test]
fn blob_shorter_than_the_key_table_is_an_error() {
    let short = vec![0u8; 108];
    let err = KeyTable::parse(&short).unwrap_err();
    assert!(
        format!("{err}").contains("109"),
        "错误应说明需要的长度:{err}"
    );
}

/// 畸形 target(不在已文档语义内的字节,如 0x50=80)与畸形 turboEnable
/// (非 0/1/2)返回结构化错误并指明行号与原始字节,不 panic、不猜语义。
#[test]
fn malformed_target_and_turbo_enable_are_structured_errors() {
    use lfd_station_protocol::keymap::KeyTableError;

    let bad_target = synthetic_blob(&[(7, [0x50, 0x00, 0x00])]);
    let err = KeyTable::parse(&bad_target).unwrap_err();
    match &err {
        KeyTableError::UnknownTarget { key, target } => {
            assert_eq!(key.index(), 7, "错误指明行(键)id");
            assert_eq!(*target, 0x50, "错误带上原始字节");
        }
        other => panic!("应为 UnknownTarget,得到 {other:?}"),
    }

    let bad_enable = synthetic_blob(&[(9, [0xff, 0x07, 0x00])]);
    let err = KeyTable::parse(&bad_enable).unwrap_err();
    match &err {
        KeyTableError::InvalidTurboEnable { key, value } => {
            assert_eq!(key.index(), 9);
            assert_eq!(*value, 7);
        }
        other => panic!("应为 InvalidTurboEnable,得到 {other:?}"),
    }
}

// ---------------------------------------------------------------------------
// 单键编辑与序列化:其余 694+ 字节逐字节保留(参考实现纪律:编码器只
// 重写被编辑的行)。
// ---------------------------------------------------------------------------

/// 解析 → 不编辑 → 序列化 == 原字节(含 0xA5 未建模填充与 identity 的
/// 两种 wire 写法、宏、键鼠、turbo 行)。
#[test]
fn round_trip_without_edits_is_byte_identical() {
    let blob = synthetic_blob(&[
        (0, [0xff, 0x01, 0x00]),  // identity(0xFF 写法,enable 字节 01)
        (4, [0x04, 0x00, 0x00]),  // identity(自身 id 写法)
        (16, [0x0e, 0x01, 0x00]), // 重映射
        (18, [0x20, 0x00, 0x00]), // 宏
        (22, [0xfe, 0x00, 0x00]), // 键鼠
        (25, [0x0c, 0x01, 0x0f]), // 重映射 + press 连发
    ]);
    let table = KeyTable::parse(&blob).unwrap();
    assert_eq!(table.to_blob(), blob, "不编辑必须逐字节一致");
}

/// 解析 → 单键重映射 → 序列化:全 blob 只有该行的 target 字节变化
/// (turbo 两字节原样保留),其余 789 字节不变。
#[test]
fn remapping_one_key_changes_only_that_rows_target_byte() {
    let blob = synthetic_blob(&[(16, [0x0e, 0x01, 0x00])]); // C → L3
    let mut table = KeyTable::parse(&blob).unwrap();
    let c = KeyId::from_index(16).unwrap();
    table.set_target(c, KeyTarget::Remap(KeyId::from_index(4).unwrap())); // C → A

    let edited = table.to_blob();
    let diffs: Vec<usize> = (0..blob.len()).filter(|&i| edited[i] != blob[i]).collect();
    assert_eq!(
        diffs,
        vec![KEY_TABLE_OFFSET + 16 * 3],
        "只有 C 行的 target 字节变化"
    );
    assert_eq!(
        edited[KEY_TABLE_OFFSET + 16 * 3],
        0x04,
        "新 target 字节 = A 的 id"
    );
    assert_eq!(
        &edited[KEY_TABLE_OFFSET + 16 * 3 + 1..KEY_TABLE_OFFSET + 16 * 3 + 3],
        &[0x01, 0x00],
        "turbo 两字节原样保留"
    );
}

/// 恢复 identity:target 字节写规范形式 0xFF(参考实现 GamepadConfig
/// 的编码分支),turbo 字节不动;Remap(自身) 同样规范化为 0xFF 的
/// identity(两种写法语义相同)。
#[test]
fn restoring_identity_writes_the_canonical_ff_target_byte() {
    let blob = synthetic_blob(&[(16, [0x0e, 0x01, 0x00]), (17, [0x05, 0x00, 0x00])]);
    let mut table = KeyTable::parse(&blob).unwrap();
    let c = KeyId::from_index(16).unwrap();
    let z = KeyId::from_index(17).unwrap();
    table.set_target(c, KeyTarget::Identity);
    table.set_target(z, KeyTarget::Remap(z)); // 重映射到自身 = 本体

    let edited = table.to_blob();
    let diffs: Vec<usize> = (0..blob.len()).filter(|&i| edited[i] != blob[i]).collect();
    assert_eq!(
        diffs,
        vec![KEY_TABLE_OFFSET + 16 * 3, KEY_TABLE_OFFSET + 17 * 3],
        "各只有 target 字节变化"
    );
    assert_eq!(edited[KEY_TABLE_OFFSET + 16 * 3], 0xff);
    assert_eq!(edited[KEY_TABLE_OFFSET + 17 * 3], 0xff);
    assert_eq!(
        table.row(c).target,
        KeyTarget::Identity,
        "重映射到自身在领域视图里就是 identity"
    );
}

/// 设置宏 / 键鼠 target:行首字节 0x20 / 0xFE,turbo 字节不动。
#[test]
fn setting_macro_and_keyboard_mouse_targets_writes_20_and_fe() {
    let mut table = KeyTable::parse(&synthetic_blob(&[])).unwrap();
    let m1 = KeyId::from_index(18).unwrap();
    let m5 = KeyId::from_index(22).unwrap();
    table.set_target(m1, KeyTarget::Macro);
    table.set_target(m5, KeyTarget::KeyboardMouse);
    let edited = table.to_blob();
    assert_eq!(edited[KEY_TABLE_OFFSET + 18 * 3], 0x20);
    assert_eq!(edited[KEY_TABLE_OFFSET + 22 * 3], 0xfe);
}

/// turbo 三态编辑:press/click/close 只改行内 turbo 两字节(参考实现
/// 关闭连发时保留 frequency 字节);close 后行仍可解析。
#[test]
fn turbo_three_states_edit_only_the_turbo_bytes() {
    let blob = synthetic_blob(&[(16, [0x0e, 0x00, 0x00])]); // C → L3,无连发
    let mut table = KeyTable::parse(&blob).unwrap();
    let c = KeyId::from_index(16).unwrap();
    let row_off = KEY_TABLE_OFFSET + 16 * 3;

    table.set_turbo(c, TurboEnable::Press, 12);
    let edited = table.to_blob();
    let diffs: Vec<usize> = (0..blob.len()).filter(|&i| edited[i] != blob[i]).collect();
    assert_eq!(diffs, vec![row_off + 1, row_off + 2]);
    assert_eq!(&edited[row_off..row_off + 3], &[0x0e, 0x01, 0x0c]);

    table.set_turbo(c, TurboEnable::Click, 8);
    assert_eq!(&table.to_blob()[row_off..row_off + 3], &[0x0e, 0x02, 0x08]);

    table.set_turbo(c, TurboEnable::Close, 8);
    let closed = table.to_blob();
    assert_eq!(
        &closed[row_off..row_off + 3],
        &[0x0e, 0x00, 0x08],
        "关闭连发保留 frequency 字节(参考实现 .close 分支)"
    );
    assert!(!table.row(c).is_turbo_active());

    // 关闭态再全量解析仍然合法(往返)
    let reparsed = KeyTable::parse(&closed).unwrap();
    assert_eq!(reparsed.row(c).turbo_enable, TurboEnable::Close);
    assert_eq!(reparsed.row(c).turbo_freq, 8);
}

/// 给 identity 键开连发:行首字节从 0xFF 改写为**自身 id**(参考实现
/// 对 .turbo(自身) 的编码;0xFF + freq>0 在参考实现里语义是 turbo(none))。
#[test]
fn enabling_turbo_on_an_identity_key_rewrites_target_to_own_id() {
    let blob = synthetic_blob(&[(5, [0xff, 0x01, 0x00])]); // B:identity
    let mut table = KeyTable::parse(&blob).unwrap();
    let b = KeyId::from_index(5).unwrap();
    table.set_turbo(b, TurboEnable::Press, 15);

    let edited = table.to_blob();
    let row_off = KEY_TABLE_OFFSET + 5 * 3;
    assert_eq!(&edited[row_off..row_off + 3], &[0x05, 0x01, 0x0f]);
    // 其余 788 字节不变(此行变化的是 target 字节与 freq 字节;enable
    // 原本就是 01,保持不变)
    let diffs: Vec<usize> = (0..blob.len()).filter(|&i| edited[i] != blob[i]).collect();
    assert_eq!(diffs, vec![row_off, row_off + 2]);
    // 领域视图:仍是"本体 + press 连发"
    let row = table.row(b);
    assert_eq!(row.target, KeyTarget::Identity);
    assert!(row.is_turbo_active());

    // 关闭后 target 字节保持自身 id(两种 identity 写法等价,不再改回 0xFF)
    table.set_turbo(b, TurboEnable::Close, 15);
    let closed = table.to_blob();
    assert_eq!(&closed[row_off..row_off + 3], &[0x05, 0x00, 0x0f]);
    assert_eq!(table.row(b).target, KeyTarget::Identity);
}

// ---------------------------------------------------------------------------
// 真实出厂基线回归:fixtures/factory-config-v30.bin = 用户设备导出的
// lfd-factory-baseline.ap4dump(v3.0,790 B,标题"常规游戏配置",无个人
// 信息)offset 30..820 的 config blob。期望语义来自笔记 06 §3.2("C/Z
// 映射到摇杆点击")与对该 blob 的逐行核对(M1..M4 = 十字键 右/左/下/上)。
// ---------------------------------------------------------------------------

use std::fs;

/// 出厂基线解析出的语义(独立字面量,来自对 blob 的逐行人读):
/// - 0..15 行(C/Z 之前)全部 identity,enable 字节是出厂写的 01、freq 0;
/// - C(16)→ L3(14)、Z(17)→ R3(15)(摇杆点击);
/// - M1..M4(18..21)→ 右/左/下/上;M5/M6 与其余行 identity;
/// - 全表无连发(freq 全 0)。
#[test]
fn factory_baseline_parses_to_the_documented_semantics() {
    let blob = fs::read("tests/fixtures/factory-config-v30.bin").expect("fixture 必须存在");
    assert_eq!(blob.len(), 790);
    assert_eq!(&blob[0..2], &[0x00, 0x03], "protoVersion LE = 3.0");

    let table = KeyTable::parse(&blob).expect("出厂基线必须解析成功");
    let key = |i: u8| KeyId::from_index(i).unwrap();
    let identity_rows = [
        0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 22, 23, 24, 25, 26, 27, 28, 29, 30,
        31,
    ];
    for i in identity_rows {
        assert_eq!(
            table.row(key(i)).target,
            KeyTarget::Identity,
            "id {i} 出厂应为 identity"
        );
    }
    let remaps: &[(u8, u8)] = &[(16, 14), (17, 15), (18, 1), (19, 3), (20, 2), (21, 0)];
    for &(from, to) in remaps {
        assert_eq!(
            table.row(key(from)).target,
            KeyTarget::Remap(key(to)),
            "id {from} 出厂重映射到 id {to}"
        );
    }
    for i in 0..32u8 {
        let row = table.row(key(i));
        assert_eq!(row.turbo_freq, 0, "出厂全表无连发(id {i})");
        assert!(!row.is_turbo_active());
    }
}

/// 出厂基线往返:解析 → 不编辑 → 序列化,790 字节逐字节一致
/// (未建模区 + 出厂 identity 行的 (FF 01 00) 写法全部原样保留)。
/// 再叠加单键编辑:只有目标行的 target 字节变化。
#[test]
fn factory_baseline_round_trips_byte_identically_and_single_edit_stays_local() {
    let blob = fs::read("tests/fixtures/factory-config-v30.bin").unwrap();
    let table = KeyTable::parse(&blob).unwrap();
    assert_eq!(table.to_blob(), blob, "不编辑必须逐字节一致");

    // M5(22)→ A:出厂 M5 是 identity(ff 01 00),编辑后只有行首字节变 0x04
    let mut edited = table;
    let m5 = KeyId::from_index(22).unwrap();
    edited.set_target(m5, KeyTarget::Remap(KeyId::from_index(4).unwrap()));
    let out = edited.to_blob();
    let diffs: Vec<usize> = (0..blob.len()).filter(|&i| out[i] != blob[i]).collect();
    assert_eq!(diffs, vec![KEY_TABLE_OFFSET + 22 * 3]);
    assert_eq!(out[KEY_TABLE_OFFSET + 22 * 3], 0x04);
}
