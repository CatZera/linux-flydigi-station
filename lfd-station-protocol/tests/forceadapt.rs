//! ForceAdapt adapter 块编解码测试(金样本 = 真机"Trig mode"屏幕菜单
//! 写入 adapter 块的实测字节,fw 6.8.3.0,2026-09-02,mac protocol.md §4;
//! 实测只记录到 byte 15,尾 4 字节未记录——预设填 0,待实机 dump 补全)。

use lfd_station_protocol::forceadapt::{
    ADAPTER_L_OFFSET, ADAPTER_R_OFFSET, AdapterConfig, AdapterMode, Side, TriggerAdapter,
};

const NORMAL: [u8; 16] = [
    0x00, 0x00, 0x0a, 0x32, 0x64, 0x01, 0xff, 0x46, 0x00, 0xff, 0x00, 0x00, 0x00, 0x00, 0x00, 0xff,
];
const RACE: [u8; 16] = [
    0x01, 0x00, 0x0a, 0x32, 0x64, 0x01, 0xff, 0x46, 0x00, 0xff, 0x00, 0x1e, 0x00, 0x00, 0x00, 0xff,
];
const RECOIL: [u8; 16] = [
    0x02, 0x00, 0x0a, 0x32, 0x64, 0x01, 0xff, 0x46, 0x00, 0xff, 0x00, 0x01, 0x32, 0x0f, 0x01, 0xff,
];
const SNIPER: [u8; 16] = [
    0x03, 0x00, 0x0a, 0x0a, 0x64, 0x01, 0xff, 0x46, 0x00, 0xff, 0x32, 0x1e, 0x01, 0x00, 0x01, 0x00,
];
const LOCK1: [u8; 16] = [
    0x04, 0x00, 0x0a, 0x0a, 0x64, 0x01, 0xff, 0x46, 0x00, 0xff, 0x28, 0xfa, 0x01, 0x00, 0x00, 0x00,
];
const VIB: [u8; 16] = [
    0x05, 0x02, 0x0a, 0x32, 0x01, 0x01, 0x01, 0x5a, 0x00, 0xff, 0x01, 0x01, 0x01, 0x5a, 0x00, 0xff,
];

#[test]
fn menu_presets_match_observed_bytes_exactly() {
    let cases = [
        (AdapterMode::Normal, NORMAL),
        (AdapterMode::Racing, RACE),
        (AdapterMode::Recoil, RECOIL),
        (AdapterMode::Sniper, SNIPER),
        (AdapterMode::Lock, LOCK1),
        (AdapterMode::Vibration, VIB),
    ];
    for (mode, sample) in cases {
        let block = TriggerAdapter::menu_preset(mode);
        assert_eq!(
            &block.bytes()[0..16],
            &sample,
            "{mode:?} 预设前 16 字节必须逐字等于实测"
        );
        assert_eq!(
            &block.bytes()[16..20],
            &[0, 0, 0, 0],
            "尾 4 字节未实测,填 0"
        );
        assert_eq!(block.mode(), Ok(mode));
    }
}

#[test]
fn lock_positions_one_two_three_map_to_40_80_120() {
    assert_eq!(
        TriggerAdapter::menu_preset(AdapterMode::Lock).bytes()[10],
        0x28
    );
    assert_eq!(TriggerAdapter::lock(80).unwrap().bytes()[10], 0x50);
    assert_eq!(TriggerAdapter::lock(120).unwrap().bytes()[10], 0x78);
    // 锁定的 params[1..3] 固定 255,1(实测:pos 255 1)
    let b = TriggerAdapter::lock(80).unwrap();
    assert_eq!(&b.bytes()[11..14], &[0xfa, 0x01, 0x00]);
}

#[test]
fn unknown_type_byte_is_an_error_not_a_panic() {
    let mut blob = [0u8; 790];
    blob[ADAPTER_L_OFFSET] = 6; // type=6 未定义
    let block = TriggerAdapter::from_blob(&blob, Side::Left).unwrap();
    assert!(block.mode().is_err());
}

#[test]
fn roundtrip_without_edit_leaves_blob_byte_identical() {
    let mut blob = [7u8; 790];
    blob[ADAPTER_L_OFFSET] = 1; // Racing
    let before = blob;
    let block = TriggerAdapter::from_blob(&blob, Side::Left).unwrap();
    block.write_into(&mut blob, Side::Left);
    assert_eq!(blob, before);
}

#[test]
fn editing_one_side_touches_only_its_twenty_bytes() {
    let mut blob = [0u8; 790];
    let block = TriggerAdapter::menu_preset(AdapterMode::Recoil);
    block.write_into(&mut blob, Side::Right);
    let changed: Vec<usize> = (0..790).filter(|&i| blob[i] != 0).collect();
    assert!(
        changed
            .iter()
            .all(|&i| (ADAPTER_R_OFFSET..ADAPTER_R_OFFSET + 20).contains(&i)),
        "变化只允许出现在右侧块内,实际 {changed:?}"
    );
    // 左侧仍是全零
    assert!(
        blob[ADAPTER_L_OFFSET..ADAPTER_L_OFFSET + 20]
            .iter()
            .all(|&b| b == 0)
    );
}

#[test]
fn set_requests_validate_ui_ranges_before_encoding() {
    // Racing: start 0–192,damping 1–255
    assert!(
        AdapterConfig::Racing {
            start: 0,
            damping: 0
        }
        .validate()
        .is_err(),
        "damping=0 越界"
    );
    assert!(
        AdapterConfig::Racing {
            start: 193,
            damping: 30
        }
        .validate()
        .is_err(),
        "start>192 越界"
    );
    // Recoil/Sniper:start 0–192,其余 1–255
    assert!(
        AdapterConfig::Recoil {
            start: 0,
            start_force: 0,
            strength: 50,
            freq: 15,
            out: true
        }
        .validate()
        .is_err()
    );
    assert!(
        AdapterConfig::Sniper {
            start: 50,
            stroke: 0,
            resistance: 1,
            out: false
        }
        .validate()
        .is_err()
    );
    // Lock: pos 20–200
    assert!(AdapterConfig::Lock { pos: 10 }.validate().is_err());
    // Vibration: scale 0–200,block 1–255,stroke 1–200,freq 1–255
    assert!(
        AdapterConfig::Vibration {
            block: 10,
            scale: 250,
            stroke: 1,
            freq: 90
        }
        .validate()
        .is_err()
    );
    assert!(
        AdapterConfig::Vibration {
            block: 10,
            scale: 50,
            stroke: 0,
            freq: 90
        }
        .validate()
        .is_err()
    );
    // 合法请求编码进 params
    let ok = AdapterConfig::Racing {
        start: 100,
        damping: 30,
    }
    .to_block()
    .unwrap();
    assert_eq!(ok.mode(), Ok(AdapterMode::Racing));
    assert_eq!(
        &ok.bytes()[10..15],
        &[100, 30, 1, 0, 0],
        "start>0 时 out=1(SS4 规则)"
    );
    let ok0 = AdapterConfig::Racing {
        start: 0,
        damping: 30,
    }
    .to_block()
    .unwrap();
    assert_eq!(
        &ok0.bytes()[10..15],
        &[0, 30, 0, 0, 0],
        "start=0 时 out 强制 0"
    );
}

#[test]
fn bind_view_exposes_the_nine_byte_bind_block() {
    let block = TriggerAdapter::menu_preset(AdapterMode::Normal);
    let bind = block.bind();
    assert_eq!(bind.bind_type, 0);
    assert_eq!(bind.filter, 10);
    assert_eq!(bind.scale, 50);
    assert_eq!(bind.params, [100, 1, 255, 70, 0]);
    assert_eq!(bind.border, 255);
}
