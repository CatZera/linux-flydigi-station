use lfd_station_protocol::command::{encode_adc_calibration, encode_module_versions_query};
use lfd_station_protocol::forceadapt::{AdapterConfig, AdapterMode, Side};
use lfd_station_protocol::gamepad_config::{
    CONFIG_V30_LEN, GamepadConfig, GripVibrationConfig, LEFT_STICK_OFFSET, LEFT_TRIGGER_OFFSET,
    MOTION_OFFSET, MotionConfig, MotionEnableType, MotionMapType, MotionUseMode, MotorConfig,
    RIGHT_STICK_OFFSET, RIGHT_TRIGGER_OFFSET, StickCurve, VIBRATION_OFFSET,
};
use lfd_station_protocol::keymap::{KEY_TABLE_OFFSET, KeyId, KeyTarget, TurboEnable};
use lfd_station_protocol::macros::{MACRO_REGION_OFFSET, Macro, MacroAction, MacroEnable, MacroEvent};
use lfd_station_protocol::profile::TITLE_OFFSET;

const FACTORY_V30: &[u8] = include_bytes!("fixtures/factory-config-v30.bin");

#[test]
fn golden_blob_parses_and_roundtrips_byte_for_byte() {
    assert_eq!(FACTORY_V30.len(), CONFIG_V30_LEN);
    let cfg = GamepadConfig::parse(FACTORY_V30).expect("出厂金样本应能完整解析");

    assert_eq!(cfg.proto_version, 0x0300);
    assert_eq!(cfg.package_count, 0x4c);
    assert_eq!(cfg.data_version, 0x0004);
    assert_eq!(cfg.title, "常规游戏配置");

    assert_eq!(cfg.left_stick.curve, StickCurve::Default);
    assert_eq!(cfg.left_stick.dead_zone, 0);
    assert_eq!((cfg.left_stick.p1x, cfg.left_stick.p1y), (15, 23));
    assert_eq!((cfg.left_stick.p2x, cfg.left_stick.p2y), (127, 127));
    assert_eq!(cfg.left_stick.end, 127);
    assert_eq!(cfg.left_stick, cfg.right_stick);

    assert_eq!(cfg.left_trigger.kind, 0);
    assert_eq!(cfg.left_trigger.zero, 0);
    assert_eq!(cfg.left_trigger.end, 255);
    assert_eq!(cfg.left_trigger, cfg.right_trigger);

    assert_eq!(cfg.motion.map_type, MotionMapType::Off);
    assert_eq!(cfg.motion.enable_key1, 12);
    assert_eq!(cfg.motion.enable_type, MotionEnableType::Click);
    assert_eq!(cfg.motion.dead_zone, 4);
    assert_eq!(cfg.motion.sensitivity, 25);
    assert_eq!(cfg.motion.use_mode, MotionUseMode::Fps);
    assert_eq!(cfg.motion.enable_key2, 0);

    assert!(cfg.vibration.enabled);
    assert_eq!(
        cfg.vibration.left,
        MotorConfig {
            enabled: true,
            min: 0x4a,
            max: 0xff,
            scale: 0x3c,
        }
    );
    assert_eq!(
        cfg.vibration.right,
        MotorConfig {
            enabled: true,
            min: 0x64,
            max: 0xf0,
            scale: 0x3c,
        }
    );

    assert_eq!(cfg.left_forceadapt.mode(), Ok(AdapterMode::Normal));
    assert_eq!(cfg.right_forceadapt.mode(), Ok(AdapterMode::Normal));
    assert!(cfg.macros.macros().is_empty());

    let encoded = cfg.encode();
    assert_eq!(encoded, FACTORY_V30, "无修改的 encode 必须逐字节等于金样本");
}

#[test]
fn targeted_mutations_only_patch_changed_regions() {
    // 1. 摇杆曲线预设与自定义
    let mut cfg = GamepadConfig::parse(FACTORY_V30).unwrap();
    cfg.left_stick.apply_curve_preset(StickCurve::Quick);
    cfg.right_stick.apply_curve_preset(StickCurve::Slow);
    let out = cfg.encode();
    assert_eq!(&out[..LEFT_STICK_OFFSET], &FACTORY_V30[..LEFT_STICK_OFFSET]);
    assert_eq!(
        &out[LEFT_STICK_OFFSET..RIGHT_STICK_OFFSET],
        &[1, 0, 64, 96, 127, 127, 127]
    );
    assert_eq!(
        &out[RIGHT_STICK_OFFSET..LEFT_TRIGGER_OFFSET],
        &[2, 0, 64, 32, 127, 127, 127]
    );
    assert_eq!(
        &out[LEFT_TRIGGER_OFFSET..],
        &FACTORY_V30[LEFT_TRIGGER_OFFSET..]
    );

    let mut custom = cfg.left_stick;
    custom.apply_curve_preset(StickCurve::Custom);
    assert_eq!(custom.curve, StickCurve::Custom);
    assert_eq!((custom.p1x, custom.p1y), (64, 96));

    // 2. 扳机行程
    let mut cfg = GamepadConfig::parse(FACTORY_V30).unwrap();
    cfg.left_trigger.zero = 10;
    cfg.left_trigger.end = 220;
    cfg.right_trigger.kind = 1;
    let out = cfg.encode();
    assert_eq!(
        &out[..LEFT_TRIGGER_OFFSET],
        &FACTORY_V30[..LEFT_TRIGGER_OFFSET]
    );
    assert_eq!(&out[LEFT_TRIGGER_OFFSET..RIGHT_TRIGGER_OFFSET], &[0, 10, 0, 0, 255, 255, 220]);
    assert_eq!(&out[RIGHT_TRIGGER_OFFSET..MOTION_OFFSET], &[1, 0, 0, 0, 255, 255, 255]);
    assert_eq!(&out[MOTION_OFFSET..], &FACTORY_V30[MOTION_OFFSET..]);

    // 3. 体感映射
    let mut cfg = GamepadConfig::parse(FACTORY_V30).unwrap();
    cfg.motion = MotionConfig {
        map_type: MotionMapType::RightStick,
        enable_key1: 18,
        enable_type: MotionEnableType::Press,
        dead_zone: 6,
        sensitivity: 40,
        use_mode: MotionUseMode::Racer,
        enable_key2: 19,
    };
    let out = cfg.encode();
    assert_eq!(&out[..MOTION_OFFSET], &FACTORY_V30[..MOTION_OFFSET]);
    assert_eq!(
        &out[MOTION_OFFSET..VIBRATION_OFFSET],
        &[2, 18, 1, 6, 40, 40, 1, 19]
    );
    assert_eq!(&out[VIBRATION_OFFSET..], &FACTORY_V30[VIBRATION_OFFSET..]);

    // 4. 握把震动
    let mut cfg = GamepadConfig::parse(FACTORY_V30).unwrap();
    cfg.vibration = GripVibrationConfig {
        enabled: false,
        left: MotorConfig {
            enabled: true,
            min: 10,
            max: 90,
            scale: 80,
        },
        right: MotorConfig {
            enabled: false,
            min: 20,
            max: 100,
            scale: 50,
        },
    };
    let out = cfg.encode();
    assert_eq!(&out[..VIBRATION_OFFSET], &FACTORY_V30[..VIBRATION_OFFSET]);
    assert_eq!(
        &out[VIBRATION_OFFSET..VIBRATION_OFFSET + 9],
        &[1, 0, 10, 90, 80, 1, 20, 100, 50]
    );
    assert_eq!(
        &out[VIBRATION_OFFSET + 9..],
        &FACTORY_V30[VIBRATION_OFFSET + 9..]
    );

    // 5. 键表与 ForceAdapt 与宏与标题
    let mut cfg = GamepadConfig::parse(FACTORY_V30).unwrap();
    let key_m1 = KeyId::from_name("M1").unwrap();
    let key_a = KeyId::from_name("A").unwrap();
    cfg.keys.set_target(key_m1, KeyTarget::Remap(key_a));
    cfg.keys.set_turbo(key_a, TurboEnable::Press, 12);
    cfg.left_forceadapt = AdapterConfig::Lock { pos: 100 }.to_block().unwrap();
    cfg.right_forceadapt = AdapterConfig::Racing {
        start: 10,
        damping: 50,
    }
    .to_block()
    .unwrap();
    cfg.macros
        .set_macro(Macro {
            key: key_m1,
            enable: MacroEnable::Press,
            actions: vec![
                MacroAction {
                    t_ms: 0,
                    key: key_a,
                    event: MacroEvent::Press,
                },
                MacroAction {
                    t_ms: 50,
                    key: key_a,
                    event: MacroEvent::Release,
                },
            ],
        })
        .unwrap();
    cfg.set_title("FPS配置").unwrap();

    let out = cfg.encode();
    assert_eq!(&out[..KEY_TABLE_OFFSET], &FACTORY_V30[..KEY_TABLE_OFFSET]);
    assert_eq!(
        &out[109..Side::Left.offset()],
        &FACTORY_V30[109..Side::Left.offset()]
    );
    assert_eq!(
        &out[225..MACRO_REGION_OFFSET],
        &FACTORY_V30[225..MACRO_REGION_OFFSET]
    );
    assert_eq!(&out[768..TITLE_OFFSET], &FACTORY_V30[768..TITLE_OFFSET]);

    let reparsed = GamepadConfig::parse(&out).unwrap();
    assert_eq!(reparsed.keys.row(key_m1).target, KeyTarget::Remap(key_a));
    assert_eq!(reparsed.keys.row(key_a).turbo_enable, TurboEnable::Press);
    assert_eq!(reparsed.keys.row(key_a).turbo_freq, 12);
    assert_eq!(reparsed.left_forceadapt.mode(), Ok(AdapterMode::Lock));
    assert_eq!(reparsed.right_forceadapt.mode(), Ok(AdapterMode::Racing));
    assert_eq!(reparsed.macros.macros().len(), 1);
    assert_eq!(reparsed.title, "FPS配置");
}

#[test]
fn reset_to_factory_clears_edits_while_preserving_title() {
    let mut cfg = GamepadConfig::parse(FACTORY_V30).unwrap();
    let key_m1 = KeyId::from_name("M1").unwrap();
    let key_a = KeyId::from_name("A").unwrap();

    cfg.set_title("保留标题").unwrap();
    cfg.keys.set_target(key_m1, KeyTarget::Macro);
    cfg.left_stick.apply_curve_preset(StickCurve::Quick);
    cfg.left_trigger.zero = 30;
    cfg.left_forceadapt = AdapterConfig::Lock { pos: 120 }.to_block().unwrap();
    cfg.motion.map_type = MotionMapType::Mouse;
    cfg.vibration.enabled = false;
    cfg.macros
        .set_macro(Macro {
            key: key_m1,
            enable: MacroEnable::Once,
            actions: vec![MacroAction {
                t_ms: 0,
                key: key_a,
                event: MacroEvent::Press,
            }],
        })
        .unwrap();

    cfg.reset_to_factory();
    let out = cfg.encode();
    let reset = GamepadConfig::parse(&out).unwrap();

    assert_eq!(reset.title, "保留标题");
    assert_eq!(reset.keys.row(key_m1).target, KeyTarget::Identity);
    assert_eq!(reset.left_stick.curve, StickCurve::Default);
    assert_eq!((reset.left_stick.p1x, reset.left_stick.p1y), (15, 23));
    assert_eq!(reset.left_trigger.zero, 0);
    assert_eq!(reset.left_trigger.end, 255);
    assert_eq!(reset.left_forceadapt.mode(), Ok(AdapterMode::Normal));
    assert_eq!(reset.motion.map_type, MotionMapType::Off);
    assert_eq!(reset.motion.dead_zone, 4);
    assert_eq!(reset.motion.sensitivity, 25);
    assert_eq!(reset.motion.enable_key1, 0xFF);
    assert_eq!(reset.motion.enable_key2, 0xFF);
    assert!(reset.vibration.enabled);
    assert_eq!(
        reset.vibration.left,
        MotorConfig {
            enabled: true,
            min: 0,
            max: 100,
            scale: 100,
        }
    );
    assert!(reset.macros.macros().is_empty());
}

#[test]
fn module_versions_and_adc_calibration_frames_match_spec() {
    assert_eq!(
        encode_module_versions_query(),
        [0x05, 0xf5, 0x01, 0, 0, 0, 0, 0, 0, 0, 0, 0]
    );
    assert_eq!(
        encode_adc_calibration(true),
        [0x05, 0xe2, 0x01, 0, 0, 0, 0, 0, 0, 0, 0, 0]
    );
    assert_eq!(
        encode_adc_calibration(false),
        [0x05, 0xe2, 0x02, 0, 0, 0, 0, 0, 0, 0, 0, 0]
    );
}
