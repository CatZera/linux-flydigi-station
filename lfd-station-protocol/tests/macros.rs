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
    assert!(
        region.len() <= MACRO_REGION_LEN,
        "测试构造:宏区最长 538 字节"
    );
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
        0x00, 0x00, 0x04, 0x01, 0x0a, 0x00, 0x04, 0x00, 0x14, 0x00, 0x05, 0x01, 0x1e, 0x00, 0x05,
        0x00, 0x13, 0x01, 0x00, 0x03, // M2:1 步,enable=click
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
        0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x12, 0x04, 0x00, 0x02, 0x00, 0x00, 0x04, 0x01, 0x0a,
        0x00, 0x04, 0x00, 0x14, 0x00, 0x05, 0x01, 0x1e, 0x00, 0x05, 0x00,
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
    assert!(table.macros().is_empty(), "count=0 → 没有宏,不做任何猜测");
    assert_eq!(table.to_blob(), blob, "不编辑必须逐字节一致");
}

// ---------------------------------------------------------------------------
// 畸形宏区:布局越界/自相矛盾 → 结构化错误(位置 + 原始值),不 panic、
// 不猜语义、不静默丢弃(参考实现对畸形是宽容跳过,我们是编解码器,
// 宁可报错)。
// ---------------------------------------------------------------------------

use lfd_station_protocol::macros::MacroTableError;

/// blob 短于宏区末尾(230 + 538 = 768)→ BlobTooShort,错误信息说明
/// 需要的长度。
#[test]
fn blob_shorter_than_the_macro_region_is_an_error() {
    let short = vec![0u8; 767];
    let err = MacroTable::parse(&short).unwrap_err();
    match &err {
        MacroTableError::BlobTooShort { len } => assert_eq!(*len, 767),
        other => panic!("应为 BlobTooShort,得到 {other:?}"),
    }
    assert!(
        format!("{err}").contains("768"),
        "错误应说明需要的长度:{err}"
    );
}

/// count 字节 6(> SS4 MAX_HONG_NUMS 5)→ InvalidMacroCount,错误信息
/// 带原始字节与上限。
#[test]
fn count_above_the_ss4_limit_is_an_error() {
    let blob = synthetic_blob(&[0x06, 0, 0, 0, 0, 0]);
    let err = MacroTable::parse(&blob).unwrap_err();
    match &err {
        MacroTableError::InvalidMacroCount { count } => assert_eq!(*count, 6),
        other => panic!("应为 InvalidMacroCount,得到 {other:?}"),
    }
    assert!(format!("{err}").contains("5"), "错误应说明上限 5:{err}");
}

/// 逐宏字节的畸形:key 字节 0x20(32,不是键 id)、enable 字节 4、
/// 动作 key 字节 0xFF、event 字节 2 —— 各自结构化报错并指明第几个宏。
#[test]
fn malformed_macro_bytes_are_structured_errors() {
    // 绑定键字节 0x20 = 32,超出 0..=31
    let bad_key = synthetic_blob(&[
        0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x20, 0x01, 0x00, 0x02, 0x00, 0x00, 0x04, 0x01,
    ]);
    match MacroTable::parse(&bad_key).unwrap_err() {
        MacroTableError::InvalidMacroKey { index, key } => {
            assert_eq!(index, 0);
            assert_eq!(key, 0x20);
        }
        other => panic!("应为 InvalidMacroKey,得到 {other:?}"),
    }

    // enable 字节 4(只有 0 none/1 once/2 press/3 click)
    let bad_enable = synthetic_blob(&[
        0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x12, 0x01, 0x00, 0x04, 0x00, 0x00, 0x04, 0x01,
    ]);
    match MacroTable::parse(&bad_enable).unwrap_err() {
        MacroTableError::InvalidMacroEnable { index, value } => {
            assert_eq!(index, 0);
            assert_eq!(value, 4);
        }
        other => panic!("应为 InvalidMacroEnable,得到 {other:?}"),
    }

    // 动作里的 key 字节 0xFF
    let bad_action_key = synthetic_blob(&[
        0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x12, 0x01, 0x00, 0x02, 0x00, 0x00, 0xff, 0x01,
    ]);
    match MacroTable::parse(&bad_action_key).unwrap_err() {
        MacroTableError::InvalidMacroKey { index, key } => {
            assert_eq!(index, 0);
            assert_eq!(key, 0xFF, "错误同样带上动作 key 的原始字节");
        }
        other => panic!("应为 InvalidMacroKey,得到 {other:?}"),
    }

    // 动作里的 event 字节 2(只有 0 松/1 按)
    let bad_event = synthetic_blob(&[
        0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x12, 0x01, 0x00, 0x02, 0x00, 0x00, 0x04, 0x02,
    ]);
    match MacroTable::parse(&bad_event).unwrap_err() {
        MacroTableError::InvalidMacroEvent {
            index,
            action,
            value,
        } => {
            assert_eq!(index, 0);
            assert_eq!(action, 0, "错误指明第几步动作");
            assert_eq!(value, 2);
        }
        other => panic!("应为 InvalidMacroEvent,得到 {other:?}"),
    }
}

/// 偏移表畸形:指向宏体之外(> 133 单位)、相邻倒挂 → 结构化错误。
#[test]
fn malformed_offset_table_is_a_structured_error() {
    // 宏 0 起点 0x86 = 134 单位 > 133(宏体容量)
    let beyond = synthetic_blob(&[0x01, 0x86, 0x00, 0x00, 0x00, 0x00]);
    match MacroTable::parse(&beyond).unwrap_err() {
        MacroTableError::BadOffset { index, offset } => {
            assert_eq!(index, 0);
            assert_eq!(offset, 134);
        }
        other => panic!("应为 BadOffset,得到 {other:?}"),
    }

    // count=2、偏移表 [05, 00, …]:宏 0 的槽 5..0 倒挂
    let inverted = synthetic_blob(&[0x02, 0x05, 0x00, 0x00, 0x00, 0x00]);
    match MacroTable::parse(&inverted).unwrap_err() {
        MacroTableError::SlotsOutOfOrder { index, start, end } => {
            assert_eq!(index, 0);
            assert_eq!((start, end), (5, 0));
        }
        other => panic!("应为 SlotsOutOfOrder,得到 {other:?}"),
    }

    // count=2、偏移表 [00, 00, …]:宏 0 的槽 0..0 为空(放不下 4 字节头)
    let empty_slot = synthetic_blob(&[0x02, 0x00, 0x00, 0x00, 0x00, 0x00]);
    assert!(matches!(
        MacroTable::parse(&empty_slot).unwrap_err(),
        MacroTableError::SlotsOutOfOrder { .. }
    ));
}

/// actionCount 与偏移表划出的槽自相矛盾(声明的动作放不下)→ 结构化
/// 错误。非最后宏:槽 20 字节却声明 8 步(4+32=36 > 20);最后宏:
/// 声明 200 步(4+800=804 > 整个宏体 532)。
#[test]
fn action_count_larger_than_the_slot_is_an_error() {
    let chained = synthetic_blob(&[
        0x02, 0x00, 0x05, 0x00, 0x00, 0x00, // 宏 0 槽 0..5(20 字节)
        0x12, 0x08, 0x00, 0x02, // 声明 8 步
    ]);
    match MacroTable::parse(&chained).unwrap_err() {
        MacroTableError::ActionCountMismatch {
            index,
            declared,
            available,
        } => {
            assert_eq!(index, 0);
            assert_eq!(declared, 8);
            assert_eq!(available, 20);
        }
        other => panic!("应为 ActionCountMismatch,得到 {other:?}"),
    }

    let lone = synthetic_blob(&[
        0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x12, 0xc8, 0x00, 0x02, // 声明 200 步
    ]);
    match MacroTable::parse(&lone).unwrap_err() {
        MacroTableError::ActionCountMismatch {
            index, declared, ..
        } => {
            assert_eq!(index, 0);
            assert_eq!(declared, 200);
        }
        other => panic!("应为 ActionCountMismatch,得到 {other:?}"),
    }
}

/// 最后一个宏的槽到宏区末尾,槽尾的 0xFF 填充是正常形态(参考实现
/// 编码就这么写):只按 actionCount 读,不能把填充当畸形。
#[test]
fn trailing_padding_after_the_last_macro_is_not_an_error() {
    let mut region = vec![0xffu8; MACRO_REGION_LEN];
    region[0..6].copy_from_slice(&[0x01, 0x00, 0x00, 0x00, 0x00, 0x00]);
    region[6..10].copy_from_slice(&[0x12, 0x01, 0x00, 0x02]);
    region[10..14].copy_from_slice(&[0x05, 0x00, 0x04, 0x01]); // t=50ms A 按
    let table = MacroTable::parse(&synthetic_blob(&region)).expect("尾部填充是正常形态");
    let macros = table.macros();
    assert_eq!(macros.len(), 1);
    assert_eq!(macros[0].actions.len(), 1);
    assert_eq!(macros[0].actions[0].t_ms, 50);
}

// ---------------------------------------------------------------------------
// 写入:整表替换重写宏区(偏移表/count 重算,整区 0xFF 填充后写头部+
// 宏体,照参考实现 encodeMacros),宏区外字节逐字节保留。
// ---------------------------------------------------------------------------

use lfd_station_protocol::macros::{Macro, MacroAction};

/// 领域构造:M1 上 4 步宏(与解析金样本同一形状,t_ms 为累计毫秒)。
fn m1_combo() -> Macro {
    Macro {
        key: key(18),
        enable: MacroEnable::Press,
        actions: vec![
            MacroAction {
                t_ms: 0,
                key: key(4),
                event: MacroEvent::Press,
            },
            MacroAction {
                t_ms: 100,
                key: key(4),
                event: MacroEvent::Release,
            },
            MacroAction {
                t_ms: 200,
                key: key(5),
                event: MacroEvent::Press,
            },
            MacroAction {
                t_ms: 300,
                key: key(5),
                event: MacroEvent::Release,
            },
        ],
    }
}

/// 期望的宏区字节(独立手写,照参考实现 encodeMacros 的编码):
/// count=1、偏移表 00 00 00 00 00、宏体、其余 0xFF 填满 538 字节。
fn expected_region(macros: &[&[u8]]) -> Vec<u8> {
    let mut region = vec![0xffu8; MACRO_REGION_LEN];
    let mut filled = 0usize;
    for chunk in macros {
        region[filled..filled + chunk.len()].copy_from_slice(chunk);
        filled += chunk.len();
    }
    region
}

/// 写一个宏:宏区字节 == 手写金样本;宏区外 252 + 后 22 字节全部不变;
/// 再解析回来领域视图一致(wire 的 t 是累计 ×10ms,毫秒往返无损)。
#[test]
fn writing_one_macro_encodes_the_golden_region_bytes() {
    let blob = synthetic_blob(&[0x00, 0, 0, 0, 0, 0]); // 空宏区
    let mut table = MacroTable::parse(&blob).unwrap();
    table.set_macros(&[m1_combo()]).expect("合法宏必须写入成功");

    let edited = table.to_blob();
    let expect = expected_region(&[
        &[0x01, 0x00, 0x00, 0x00, 0x00, 0x00], // count=1,宏 0 起点 0 单位
        &[0x12, 0x04, 0x00, 0x02],             // M1,4 步 LE,press
        &[0x00, 0x00, 0x04, 0x01],             // 0ms  A 按
        &[0x0a, 0x00, 0x04, 0x00],             // 100ms A 松
        &[0x14, 0x00, 0x05, 0x01],             // 200ms B 按
        &[0x1e, 0x00, 0x05, 0x00],             // 300ms B 松
    ]);
    assert_eq!(
        &edited[MACRO_REGION_OFFSET..MACRO_REGION_OFFSET + MACRO_REGION_LEN],
        &expect[..],
        "宏区字节必须是手写金样本"
    );

    // 宏区外逐字节保留
    let diffs: Vec<usize> = (0..blob.len()).filter(|&i| edited[i] != blob[i]).collect();
    assert!(
        diffs
            .iter()
            .all(|&i| (MACRO_REGION_OFFSET..MACRO_REGION_OFFSET + MACRO_REGION_LEN).contains(&i)),
        "改动只允许落在宏区内,实际 diffs {diffs:?}"
    );
    assert_eq!(edited.len(), 790, "blob 总长不变");

    // 写后重解析:领域视图一致(往返)
    let reparsed = MacroTable::parse(&edited).unwrap();
    assert_eq!(reparsed.macros(), vec![m1_combo()]);
}

/// 写两个宏:偏移表链式重算(第 2 项 = 宏 0 的大小 5 单位)。
#[test]
fn writing_two_macros_recalculates_the_offset_chain() {
    let m2 = Macro {
        key: key(19),
        enable: MacroEnable::Click,
        actions: vec![MacroAction {
            t_ms: 0,
            key: key(12),
            event: MacroEvent::Press,
        }],
    };
    let mut table = MacroTable::parse(&synthetic_blob(&[0x00, 0, 0, 0, 0, 0])).unwrap();
    table.set_macros(&[m1_combo(), m2]).unwrap();

    let edited = table.to_blob();
    let expect = expected_region(&[
        &[0x02, 0x00, 0x05, 0x00, 0x00, 0x00], // count=2,宏 1 起点 5 单位
        &[0x12, 0x04, 0x00, 0x02],
        &[0x00, 0x00, 0x04, 0x01],
        &[0x0a, 0x00, 0x04, 0x00],
        &[0x14, 0x00, 0x05, 0x01],
        &[0x1e, 0x00, 0x05, 0x00],
        &[0x13, 0x01, 0x00, 0x03], // M2,1 步,click
        &[0x00, 0x00, 0x0c, 0x01], // 0ms L2 按
    ]);
    assert_eq!(
        &edited[MACRO_REGION_OFFSET..MACRO_REGION_OFFSET + MACRO_REGION_LEN],
        &expect[..]
    );
}

/// 清空宏表:count=0、偏移表全零、整区 0xFF——与出厂基线的宏区形态
/// 完全一致(参考实现 encodeMacros([]) 就这么写),因此在出厂 blob 上
/// 空写入是逐字节 no-op。
#[test]
fn clearing_macros_on_the_factory_baseline_is_a_byte_noop() {
    let blob = fs::read("tests/fixtures/factory-config-v30.bin").unwrap();
    let mut table = MacroTable::parse(&blob).unwrap();
    table.set_macros(&[]).expect("清空宏表必须成功");
    assert_eq!(table.to_blob(), blob, "空表写入 == 出厂形态,逐字节一致");
}

// ---------------------------------------------------------------------------
// 写入上限与前置拒绝(SS4 常量):宏数 ≤ 5、每宏 ≤ 64 步、宏体 ≤ 532 B、
// 时间点 10ms 整倍数且 ≤ 655350ms 且不降。拒绝发生在改字节之前。
// ---------------------------------------------------------------------------

/// 构造绑定在指定键上的 n 步宏(时间点 0,10,20,…,全部 10ms 倍数)。
fn step_macro(key_id: u8, steps: usize) -> Macro {
    Macro {
        key: key(key_id),
        enable: MacroEnable::Once,
        actions: (0..steps)
            .map(|i| MacroAction {
                t_ms: (i as u32) * 10,
                key: key(4),
                event: MacroEvent::Press,
            })
            .collect(),
    }
}

/// 第 6 个宏被拒绝:TooManyMacros;且拒绝是原子的——blob 一个字节
/// 都没动(前置拒绝:发帧前报错)。
#[test]
fn a_sixth_macro_is_rejected_before_any_byte_changes() {
    let mut table = MacroTable::parse(&synthetic_blob(&[0x00, 0, 0, 0, 0, 0])).unwrap();
    for id in 0..5u8 {
        table
            .set_macro(step_macro(18 + id, 1))
            .unwrap_or_else(|e| panic!("前 5 个宏(id {})必须能写入:{e}", 18 + id));
    }
    assert_eq!(table.macros().len(), 5);
    let before = table.to_blob();

    let err = table.set_macro(step_macro(23, 1)).unwrap_err();
    match &err {
        MacroTableError::TooManyMacros { count } => assert_eq!(*count, 6),
        other => panic!("应为 TooManyMacros,得到 {other:?}"),
    }
    assert!(format!("{err}").contains("5"), "错误应说明上限 5:{err}");
    assert_eq!(table.to_blob(), before, "拒绝后 blob 必须一字节未动");
}

/// 每宏 > 64 步被拒绝:TooManyActions 指明绑定键与步数。
#[test]
fn more_than_sixty_four_actions_in_one_macro_is_rejected() {
    let mut table = MacroTable::parse(&synthetic_blob(&[0x00, 0, 0, 0, 0, 0])).unwrap();
    let err = table.set_macro(step_macro(18, 65)).unwrap_err();
    match &err {
        MacroTableError::TooManyActions {
            key: binding,
            count,
        } => {
            assert_eq!(*binding, key(18), "错误指明绑定键 M1");
            assert_eq!(*count, 65);
        }
        other => panic!("应为 TooManyActions,得到 {other:?}"),
    }
    // 64 步本身合法(单宏 260 字节 < 532)
    table.set_macro(step_macro(18, 64)).expect("64 步在上限内");
    assert_eq!(table.macros()[0].actions.len(), 64);
}

/// 宏区装不下被拒绝:5 个 64 步宏 = 5 × 260 = 1300 字节 > 532。这是
/// "每宏 ≤64 步"之外独立的容量事实(偏移表按 4 字节单位,整个宏体
/// 只有 133 单位)。
#[test]
fn a_macro_set_that_overflows_the_region_is_rejected() {
    let mut table = MacroTable::parse(&synthetic_blob(&[0x00, 0, 0, 0, 0, 0])).unwrap();
    let full: Vec<Macro> = (0..5u8).map(|id| step_macro(18 + id, 64)).collect();
    let err = table.set_macros(&full).unwrap_err();
    match &err {
        MacroTableError::RegionOverflow { needed, available } => {
            assert_eq!(*needed, 6 + 5 * (4 + 64 * 4), "头 6 字节 + 5 × 260");
            assert_eq!(*available, MACRO_REGION_LEN);
        }
        other => panic!("应为 RegionOverflow,得到 {other:?}"),
    }
    // 反向边界:4 个 64 步 + 1 个 63 步 = 1048+… 不行?算一下:
    // 4 × 260 + 256 = 1296 仍 > 532 —— 宏区实际只能装下约 2 个 64 步宏。
    // 2 × 260 = 520 ≤ 532,这是能装下的最大组合之一。
    let fits: Vec<Macro> = (0..2u8).map(|id| step_macro(18 + id, 64)).collect();
    table
        .set_macros(&fits)
        .expect("2 个 64 步宏 = 520 字节,装得下");
}

/// 时间点三宗罪:不是 10ms 整倍数(7ms)、超过 u16 × 10ms 上限
/// (655360ms > 655350ms)、比上一步晚倒退 —— 各自结构化报错并指明
/// 第几步;相同时间点(同拍两事件)合法。
#[test]
fn bad_time_points_are_rejected_with_the_step_index() {
    let mut table = MacroTable::parse(&synthetic_blob(&[0x00, 0, 0, 0, 0, 0])).unwrap();
    let mk = |times: &[u32]| Macro {
        key: key(18),
        enable: MacroEnable::Press,
        actions: times
            .iter()
            .map(|&t| MacroAction {
                t_ms: t,
                key: key(4),
                event: MacroEvent::Press,
            })
            .collect(),
    };

    let err = table.set_macro(mk(&[0, 7])).unwrap_err();
    match &err {
        MacroTableError::TimeNotAligned {
            key: binding,
            index,
            t_ms,
        } => {
            assert_eq!(*binding, key(18));
            assert_eq!(*index, 1, "错误指明第几步");
            assert_eq!(*t_ms, 7);
        }
        other => panic!("应为 TimeNotAligned,得到 {other:?}"),
    }
    assert!(
        format!("{err}").contains("10"),
        "错误应说明 10ms 单位:{err}"
    );

    match table.set_macro(mk(&[0, 655_360])).unwrap_err() {
        MacroTableError::TimeTooLarge { index, t_ms, .. } => {
            assert_eq!(index, 1);
            assert_eq!(t_ms, 655_360);
        }
        other => panic!("应为 TimeTooLarge,得到 {other:?}"),
    }
    // 恰好 655350ms(u16 × 10ms 的最大累计时间点)合法
    table
        .set_macro(mk(&[0, 655_350]))
        .expect("u16 上限内的时间点合法");

    let mut two = MacroTable::parse(&synthetic_blob(&[0x00, 0, 0, 0, 0, 0])).unwrap();
    match two.set_macro(mk(&[100, 50])).unwrap_err() {
        MacroTableError::TimeDecreasing { index, t_ms, .. } => {
            assert_eq!(index, 1);
            assert_eq!(t_ms, 50);
        }
        other => panic!("应为 TimeDecreasing,得到 {other:?}"),
    }

    // 相同时间点:同拍"按下又松开"是合法 wire 形态,不拒
    two.set_macro(mk(&[100, 100]))
        .expect("时间点不降即可,相同合法");
}

/// set_macro 是按绑定键的 upsert:新键追加、同键替换(其余宏保持)。
#[test]
fn set_macro_upserts_by_binding_key() {
    let mut table = MacroTable::parse(&synthetic_blob(&[0x00, 0, 0, 0, 0, 0])).unwrap();

    table.set_macro(m1_combo()).expect("空表写入 M1 宏");
    assert_eq!(table.macros(), vec![m1_combo()]);

    // 同键替换:M1 换成 1 步宏,数量不变
    let replacement = step_macro(18, 1);
    table.set_macro(replacement.clone()).unwrap();
    assert_eq!(table.macros(), vec![replacement.clone()]);

    // 新键追加:M2 追加在后面
    let m2 = step_macro(19, 2);
    table.set_macro(m2.clone()).unwrap();
    assert_eq!(table.macros(), vec![replacement, m2]);
}

// ---------------------------------------------------------------------------
// JSON 宏文件(工单定的形态;模块文档是它的正式定义):
//
//   {"version":1,"key":"M1","enable":"press",
//    "actions":[{"t_ms":0,"key":"A","event":"press"}, …]}
//
// 键名/使能/事件用键表与枚举的人话名;t_ms 是累计毫秒时间点(内部
// 换算成 wire 的 ×10ms 拍)。解析严格:坏文件人话报错,不发帧。
// ---------------------------------------------------------------------------

use lfd_station_protocol::macros::Macro as MacroDomain;

/// 工单建议形态的合法宏文件 → 领域宏(与 m1_combo 同一形状)。
#[test]
fn parses_a_valid_macro_json_file() {
    let json = r#"{
        "version": 1,
        "key": "M1",
        "enable": "press",
        "actions": [
            {"t_ms": 0,   "key": "A", "event": "press"},
            {"t_ms": 100, "key": "A", "event": "release"},
            {"t_ms": 200, "key": "B", "event": "press"},
            {"t_ms": 300, "key": "B", "event": "release"}
        ]
    }"#;
    let parsed = MacroDomain::from_json_str(json).expect("合法宏文件必须解析成功");
    assert_eq!(parsed, m1_combo(), "JSON 时间线 == wire 金样本的领域视图");
}

/// 四种使能名都能解析并映射到 wire 的 enable 字节语义。
#[test]
fn parses_all_four_enable_names() {
    for (name, enable) in [
        ("none", MacroEnable::None),
        ("once", MacroEnable::Once),
        ("press", MacroEnable::Press),
        ("click", MacroEnable::Click),
    ] {
        let json = format!(
            r#"{{"version":1,"key":"M2","enable":"{name}",
                "actions":[{{"t_ms":0,"key":"A","event":"press"}}]}}"#
        );
        let parsed = MacroDomain::from_json_str(&json)
            .unwrap_or_else(|e| panic!("enable {name} 必须合法:{e}"));
        assert_eq!(parsed.enable, enable);
    }
}

/// JSON → set_macro → wire:端到端产出的宏区字节与手工金样本一致
/// (毫秒时间点 → ×10ms 拍,0/100/200/300ms → 0/10/20/30 拍)。
#[test]
fn json_macro_written_to_a_table_encodes_the_golden_wire_bytes() {
    let json = r#"{
        "version": 1,
        "key": "M1",
        "enable": "press",
        "actions": [
            {"t_ms": 0,   "key": "A", "event": "press"},
            {"t_ms": 100, "key": "A", "event": "release"},
            {"t_ms": 200, "key": "B", "event": "press"},
            {"t_ms": 300, "key": "B", "event": "release"}
        ]
    }"#;
    let macro_ = MacroDomain::from_json_str(json).unwrap();
    let mut table = MacroTable::parse(&synthetic_blob(&[0x00, 0, 0, 0, 0, 0])).unwrap();
    table.set_macro(macro_).expect("合法宏必须写入");

    let edited = table.to_blob();
    let expect = expected_region(&[
        &[0x01, 0x00, 0x00, 0x00, 0x00, 0x00],
        &[0x12, 0x04, 0x00, 0x02],
        &[0x00, 0x00, 0x04, 0x01],
        &[0x0a, 0x00, 0x04, 0x00],
        &[0x14, 0x00, 0x05, 0x01],
        &[0x1e, 0x00, 0x05, 0x00],
    ]);
    assert_eq!(
        &edited[MACRO_REGION_OFFSET..MACRO_REGION_OFFSET + MACRO_REGION_LEN],
        &expect[..],
        "JSON 时间线换算成 wire 拍数后必须等于金样本"
    );
}

// ---------------------------------------------------------------------------
// JSON 严格拒绝:语法/结构/字段名/值域的坏文件全部人话报错(变体 +
// 路径),不产出宏,CLI 在发帧前就能拒绝。
// ---------------------------------------------------------------------------

use lfd_station_protocol::macros::{MacroJsonError, TimePointProblem};

/// 最小合法宏文件的骨架,便于逐项破坏。
fn valid_json() -> String {
    r#"{"version":1,"key":"M1","enable":"press",
        "actions":[{"t_ms":0,"key":"A","event":"press"}]}"#
        .to_string()
}

/// 把 json 里的一段文本替换掉(破坏一个字段)。
fn replaced(json: &str, from: &str, to: &str) -> String {
    json.replacen(from, to, 1)
}

#[test]
fn json_syntax_error_and_non_object_root_are_rejected() {
    let err = MacroDomain::from_json_str(r#"{"version":1, "#).unwrap_err();
    match &err {
        MacroJsonError::InvalidJson(_) => {}
        other => panic!("应为 InvalidJson,得到 {other:?}"),
    }
    assert!(
        format!("{err}").contains("JSON"),
        "语法错误应说明不是合法 JSON:{err}"
    );

    let err = MacroDomain::from_json_str("[1,2,3]").unwrap_err();
    assert_eq!(err, MacroJsonError::NotAnObject);
}

#[test]
fn unknown_json_fields_are_rejected_with_their_path() {
    let extra_top = replaced(
        &valid_json(),
        r#""version":1"#,
        r#""version":1,"macros":[]"#,
    );
    assert_eq!(
        MacroDomain::from_json_str(&extra_top).unwrap_err(),
        MacroJsonError::UnknownField {
            path: "macros".into()
        }
    );

    let extra_action = replaced(
        &valid_json(),
        r#""t_ms":0,"key":"A""#,
        r#""t_ms":0,"delay":5,"key":"A""#,
    );
    assert_eq!(
        MacroDomain::from_json_str(&extra_action).unwrap_err(),
        MacroJsonError::UnknownField {
            path: "actions[0].delay".into()
        },
        "动作里的未知字段要带 actions[i] 路径"
    );
}

#[test]
fn missing_json_fields_are_rejected_with_their_path() {
    for (remove, path) in [
        (r#""version":1,"#, "version"),
        (r#""key":"M1","#, "key"),
        (r#""enable":"press","#, "enable"),
    ] {
        let json = valid_json().replacen(remove, "", 1);
        assert_eq!(
            MacroDomain::from_json_str(&json).unwrap_err(),
            MacroJsonError::MissingField { path: path.into() },
            "去掉 {path} 后必须报缺字段"
        );
    }

    let no_actions = r#"{"version":1,"key":"M1","enable":"press"}"#;
    assert_eq!(
        MacroDomain::from_json_str(no_actions).unwrap_err(),
        MacroJsonError::MissingField {
            path: "actions".into()
        }
    );

    let no_t = replaced(&valid_json(), r#""t_ms":0,"#, "");
    assert_eq!(
        MacroDomain::from_json_str(&no_t).unwrap_err(),
        MacroJsonError::MissingField {
            path: "actions[0].t_ms".into()
        }
    );
}

#[test]
fn wrong_json_value_types_are_rejected() {
    // version 是小数
    let err =
        MacroDomain::from_json_str(&replaced(&valid_json(), "\"version\":1", "\"version\":1.5"))
            .unwrap_err();
    assert_eq!(
        err,
        MacroJsonError::WrongType {
            path: "version".into(),
            expected: "整数"
        }
    );

    // key 是数字
    let err = MacroDomain::from_json_str(&replaced(&valid_json(), r#""key":"M1""#, r#""key":5"#))
        .unwrap_err();
    assert_eq!(
        err,
        MacroJsonError::WrongType {
            path: "key".into(),
            expected: "字符串(引号包起来)"
        }
    );

    // actions 不是数组
    let err = MacroDomain::from_json_str(&replaced(
        &valid_json(),
        r#""actions":[{"t_ms":0,"key":"A","event":"press"}]"#,
        r#""actions":7"#,
    ))
    .unwrap_err();
    assert_eq!(
        err,
        MacroJsonError::WrongType {
            path: "actions".into(),
            expected: "数组"
        }
    );

    // t_ms 是小数(wire 只有 10ms 拍,小数毫秒必错)
    let err = MacroDomain::from_json_str(&replaced(&valid_json(), r#""t_ms":0"#, r#""t_ms":12.5"#))
        .unwrap_err();
    assert_eq!(
        err,
        MacroJsonError::WrongType {
            path: "actions[0].t_ms".into(),
            expected: "整数(毫秒)"
        }
    );

    // 动作项不是对象
    let err = MacroDomain::from_json_str(&replaced(
        &valid_json(),
        r#"[{"t_ms":0,"key":"A","event":"press"}]"#,
        r#"["按下A"]"#,
    ))
    .unwrap_err();
    assert_eq!(
        err,
        MacroJsonError::WrongType {
            path: "actions[0]".into(),
            expected: "对象"
        }
    );
}

#[test]
fn unknown_version_key_enable_and_event_names_are_rejected() {
    // 版本 2:留扩展,现在拒绝
    let err =
        MacroDomain::from_json_str(&replaced(&valid_json(), "\"version\":1", "\"version\":2"))
            .unwrap_err();
    assert_eq!(err, MacroJsonError::UnsupportedVersion { version: 2 });
    assert!(
        format!("{err}").contains("1"),
        "错误应说明只支持版本 1:{err}"
    );

    // 绑定键名不在键表(表里是 L1,不是 LB)
    let err =
        MacroDomain::from_json_str(&replaced(&valid_json(), r#""key":"M1""#, r#""key":"LB""#))
            .unwrap_err();
    assert_eq!(
        err,
        MacroJsonError::UnknownKey {
            path: "key".into(),
            name: "LB".into()
        }
    );

    // 动作键名不在键表
    let err = MacroDomain::from_json_str(&replaced(&valid_json(), r#""key":"A""#, r#""key":"QQ""#))
        .unwrap_err();
    assert_eq!(
        err,
        MacroJsonError::UnknownKey {
            path: "actions[0].key".into(),
            name: "QQ".into()
        }
    );
    assert!(
        format!("{err}").contains("actions[0].key"),
        "错误应带动作路径:{err}"
    );

    // enable 值不认识
    let err = MacroDomain::from_json_str(&replaced(
        &valid_json(),
        r#""enable":"press""#,
        r#""enable":"hold""#,
    ))
    .unwrap_err();
    assert_eq!(
        err,
        MacroJsonError::UnknownEnable {
            name: "hold".into()
        }
    );

    // event 值不认识(是 press/release,不是 down)
    let err = MacroDomain::from_json_str(&replaced(
        &valid_json(),
        r#""event":"press""#,
        r#""event":"down""#,
    ))
    .unwrap_err();
    assert_eq!(
        err,
        MacroJsonError::UnknownEvent {
            path: "actions[0].event".into(),
            name: "down".into()
        }
    );
}

#[test]
fn empty_or_overlong_action_lists_are_rejected() {
    let err = MacroDomain::from_json_str(&replaced(
        &valid_json(),
        r#""actions":[{"t_ms":0,"key":"A","event":"press"}]"#,
        r#""actions":[]"#,
    ))
    .unwrap_err();
    assert_eq!(err, MacroJsonError::EmptyActions);

    // 65 步:JSON 层直接拒绝(与 set_macro 的上限同源:MAX_ACTIONS)
    let steps: Vec<String> = (0..65)
        .map(|i| format!(r#"{{"t_ms":{},"key":"A","event":"press"}}"#, i * 10))
        .collect();
    let long = replaced(
        &valid_json(),
        r#""actions":[{"t_ms":0,"key":"A","event":"press"}]"#,
        &format!(r#""actions":[{}]"#, steps.join(",")),
    );
    let err = MacroDomain::from_json_str(&long).unwrap_err();
    assert_eq!(err, MacroJsonError::TooManyActions { count: 65 });
}

#[test]
fn bad_json_time_points_are_rejected_with_step_and_reason() {
    // 7ms:不是 10ms 整倍数
    let err = MacroDomain::from_json_str(&replaced(&valid_json(), r#""t_ms":0"#, r#""t_ms":7"#))
        .unwrap_err();
    assert_eq!(
        err,
        MacroJsonError::BadTimePoint {
            index: 0,
            t_ms: 7,
            problem: TimePointProblem::NotTickMultiple
        }
    );
    assert!(
        format!("{err}").contains("actions[0]"),
        "错误应指明第几步:{err}"
    );

    // 655360ms:超出 u16 × 10ms
    let too_large = r#"{"version":1,"key":"M1","enable":"once",
        "actions":[{"t_ms":0,"key":"A","event":"press"},
                   {"t_ms":655360,"key":"A","event":"release"}]}"#;
    let err = MacroDomain::from_json_str(too_large).unwrap_err();
    assert_eq!(
        err,
        MacroJsonError::BadTimePoint {
            index: 1,
            t_ms: 655360,
            problem: TimePointProblem::TooLarge
        }
    );

    // 时间线倒退
    let decreasing = r#"{"version":1,"key":"M1","enable":"once",
        "actions":[{"t_ms":100,"key":"A","event":"press"},
                   {"t_ms":50,"key":"A","event":"release"}]}"#;
    let err = MacroDomain::from_json_str(decreasing).unwrap_err();
    assert_eq!(
        err,
        MacroJsonError::BadTimePoint {
            index: 1,
            t_ms: 50,
            problem: TimePointProblem::Decreasing
        }
    );
}
