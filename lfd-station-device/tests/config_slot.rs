use std::io;

use lfd_station_device::config_slot::{
    ForceAdaptParams, delete_macro, export_fdgprofile_bytes, import_fdgprofile_bytes,
    list_profile_slots, read_config_snapshot, reset_slot_to_factory, save_slot_to_flash,
    set_forceadapt, set_keymap_entry, upsert_macro, write_config_blob, write_led_blob,
};
use lfd_station_device::transport::FakeTransport;
use lfd_station_protocol::blob::{
    CMD_READ_CONFIG_BLOB, CMD_READ_LED_BLOB, PARCEL_DATA_OFFSET, PARCEL_INDEX_OFFSET,
};
use lfd_station_protocol::command::{
    CMD_FLASH, CMD_WRITE_CONFIG_DATA, CMD_WRITE_CONFIG_START, CMD_WRITE_LED_DATA,
    CMD_WRITE_LED_START, ECHO_OFFSET, FLASH_SUB_RANDOM_ID, FLASH_SUB_SAVE,
};
use lfd_station_protocol::forceadapt::AdapterMode;
use lfd_station_protocol::gamepad_config::GamepadConfig;
use lfd_station_protocol::ipc::MacroActionPayload;
use lfd_station_protocol::keymap::{KeyId, KeyTarget, TurboEnable};
use lfd_station_protocol::led::LED_BLOB_LEN;
use lfd_station_protocol::profile::{MAX_SLOT, ProfileBlob, TITLE_END};

const FACTORY_V30: &[u8] = include_bytes!("../../lfd-station-protocol/tests/fixtures/factory-config-v30.bin");

fn make_config_blob(title: &str) -> Vec<u8> {
    let mut raw = vec![0u8; TITLE_END];
    raw[0] = 0;
    raw[1] = 3;
    let mut profile = ProfileBlob::parse(&raw).unwrap();
    profile.write_title(title).unwrap();
    profile.to_blob()
}

fn config_parcel_replies(blob: &[u8]) -> Vec<Vec<u8>> {
    blob.chunks(10)
        .enumerate()
        .map(|(i, chunk)| {
            let mut data = [0u8; 10];
            data[..chunk.len()].copy_from_slice(chunk);
            let mut frame = vec![0u8; 32];
            frame[0] = 0x04;
            frame[PARCEL_INDEX_OFFSET] = i as u8;
            frame[PARCEL_DATA_OFFSET..PARCEL_DATA_OFFSET + 10].copy_from_slice(&data);
            frame[ECHO_OFFSET] = CMD_READ_CONFIG_BLOB;
            frame
        })
        .collect()
}

fn payload_echo_frame(payload: &[u8]) -> Vec<u8> {
    let mut frame = vec![0u8; 32];
    frame[0] = 0x04;
    frame[3..3 + payload.len()].copy_from_slice(payload);
    frame
}

#[test]
fn write_config_and_led_blob_reject_non_multiple_of_ten() {
    let mut tr = FakeTransport::new();
    let err = write_config_blob(&mut tr, 0, &[0u8; 791]).unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
    assert!(tr.sent().is_empty(), "非法的长度不能发任何帧");

    let err = write_led_blob(&mut tr, 0, &[0u8; 503]).unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
    assert!(tr.sent().is_empty());

    let err = write_config_blob(&mut tr, 0, &[]).unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
}

#[test]
fn save_slot_to_flash_rejects_out_of_range_slot() {
    let mut tr = FakeTransport::new();
    let err = save_slot_to_flash(&mut tr, MAX_SLOT + 1).unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
    assert!(tr.sent().is_empty(), "越界槽位不能发任何帧");
}

#[test]
fn list_profile_slots_queries_active_reads_eight_slots_and_restores_cursor() {
    let mut tr = FakeTransport::new();
    // 1) 05 EB A0 实机抓包应答形态:r[3]=0xAA r[4]=0xAC r[5]=2
    let mut active_reply = vec![0u8; 32];
    active_reply[0] = 0x04;
    active_reply[1] = 0xff;
    active_reply[2] = 0xf0;
    active_reply[3] = 0xaa;
    active_reply[4] = 0xac;
    active_reply[5] = 2;
    active_reply[6] = 0xa0;
    active_reply[7] = 0x04;
    active_reply[15] = 0x00;
    tr.react(CMD_READ_CONFIG_BLOB, [active_reply]);

    // 2) 8 槽 config blob 读
    for slot in 0..=MAX_SLOT {
        let blob = make_config_blob(&format!("Slot{slot}"));
        tr.react(CMD_READ_CONFIG_BLOB, config_parcel_replies(&blob));
    }

    // 3) 恢复激活槽 2:先 read_config_blob(2) 定位游标,再 fire-and-forget 05 50 05 02
    tr.react(
        CMD_READ_CONFIG_BLOB,
        config_parcel_replies(&make_config_blob("Slot2")),
    );

    let listed = list_profile_slots(&mut tr).unwrap();
    assert_eq!(listed.active_slot, Some(2));
    assert!(listed.restored_active_slot);
    assert_eq!(listed.slots.len(), 8);
    assert_eq!(listed.slots[2].title.as_deref(), Some("Slot2"));
    assert!(listed.slots[2].active);
    assert_eq!(listed.slots[0].kind, "gamepad");
    assert_eq!(listed.slots[4].kind, "switch");
    assert_eq!(
        &tr.sent()[tr.sent().len() - 2..],
        &[
            vec![0x05, CMD_READ_CONFIG_BLOB, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0],
            vec![0x05, CMD_FLASH, 0x05, 2, 0, 0, 0, 0, 0, 0, 0, 0],
        ]
    );
}

#[test]
fn save_slot_to_flash_increments_random_id_big_endian() {
    let mut tr = FakeTransport::new();
    tr.react(
        CMD_FLASH,
        [payload_echo_frame(&[CMD_FLASH, FLASH_SUB_RANDOM_ID, 0x12, 0x34, 0])],
    );
    tr.react(
        CMD_FLASH,
        [payload_echo_frame(&[CMD_FLASH, FLASH_SUB_SAVE, 0x01])],
    );
    let res = save_slot_to_flash(&mut tr, 0).unwrap();
    assert_eq!(res.old_hi, 0x12);
    assert_eq!(res.old_lo, 0x34);
    assert_eq!(res.new_hi, 0x12);
    assert_eq!(res.new_lo, 0x35);
}

#[test]
fn empty_command_frame_is_rejected_without_panic() {
    let mut tr = FakeTransport::new();
    // 确认 FakeTransport 以外的 validate_command_frame 边界:通过 write_config_blob 间接测空输入已覆盖,
    // 这里再测 reset_slot_to_factory 越界槽拒绝
    let err = reset_slot_to_factory(&mut tr, 8).unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
}

fn led_parcel_replies(blob: &[u8]) -> Vec<Vec<u8>> {
    blob.chunks(10)
        .enumerate()
        .map(|(i, chunk)| {
            let mut data = [0u8; 10];
            data[..chunk.len()].copy_from_slice(chunk);
            let mut frame = vec![0u8; 32];
            frame[0] = 0x04;
            frame[PARCEL_INDEX_OFFSET] = i as u8;
            frame[PARCEL_DATA_OFFSET..PARCEL_DATA_OFFSET + 10].copy_from_slice(&data);
            frame[ECHO_OFFSET] = CMD_READ_LED_BLOB;
            frame
        })
        .collect()
}

fn write_ack_frames(count: usize, echo: u8) -> Vec<Vec<u8>> {
    let mut acks = Vec::with_capacity(count + 1);
    let mut head = vec![0u8; 32];
    head[0] = 0x04;
    head[3] = 0xFF;
    head[ECHO_OFFSET] = echo;
    acks.push(head);
    for i in 1..=count {
        let mut frame = vec![0u8; 32];
        frame[0] = 0x04;
        frame[3] = i as u8;
        frame[ECHO_OFFSET] = echo;
        acks.push(frame);
    }
    acks
}

fn setup_slot_edit(tr: &mut FakeTransport, config_blob: &[u8], led_blob: &[u8]) {
    tr.react(CMD_READ_CONFIG_BLOB, config_parcel_replies(config_blob));
    tr.react(CMD_READ_LED_BLOB, led_parcel_replies(led_blob));
    let cfg_parcels = config_blob.len() / 10;
    let mut cfg_acks = write_ack_frames(cfg_parcels, CMD_WRITE_CONFIG_START);
    tr.react(CMD_WRITE_CONFIG_START, [cfg_acks.remove(0)]);
    for ack in cfg_acks {
        tr.react(CMD_WRITE_CONFIG_DATA, [ack]);
    }
    let led_parcels = led_blob.len() / 10;
    let mut led_acks = write_ack_frames(led_parcels, CMD_WRITE_LED_START);
    tr.react(CMD_WRITE_LED_START, [led_acks.remove(0)]);
    for ack in led_acks {
        tr.react(CMD_WRITE_LED_DATA, [ack]);
    }
}

fn extract_written_config(tr: &FakeTransport) -> Vec<u8> {
    tr.sent()
        .iter()
        .filter(|f| f.len() == 14 && f[1] == CMD_WRITE_CONFIG_DATA)
        .flat_map(|f| f[2..12].iter().copied())
        .collect()
}

#[test]
fn read_config_snapshot_decodes_golden_blob_without_reading_led() {
    let mut tr = FakeTransport::new();
    tr.react(CMD_READ_CONFIG_BLOB, config_parcel_replies(FACTORY_V30));

    let snap = read_config_snapshot(&mut tr, 0).unwrap();
    assert_eq!(snap.slot, 0);
    assert_eq!(snap.proto_version, "3.0");
    assert_eq!(snap.data_version, 4);
    assert_eq!(snap.title, "常规游戏配置");
    assert_eq!(snap.keys.len(), 32);
    assert_eq!(snap.left_stick.curve, "default");
    assert_eq!(snap.left_trigger.mode, "normal");
    assert_eq!(snap.motion.map_type, "off");
    assert!(snap.vibration.enabled);
    assert!(snap.macros.is_empty());

    assert!(
        tr.sent().iter().all(|f| f[1] != CMD_READ_LED_BLOB),
        "read_config_snapshot 不应读 LED blob"
    );
}

#[test]
fn set_keymap_entry_updates_target_and_turbo() {
    let mut tr = FakeTransport::new();
    let led = vec![0xAAu8; LED_BLOB_LEN];
    setup_slot_edit(&mut tr, FACTORY_V30, &led);

    let msg = set_keymap_entry(&mut tr, 0, "M1", "A", Some("press"), Some(15)).unwrap();
    assert!(msg.contains("M1 → A"), "{msg}");

    let written = extract_written_config(&tr);
    let parsed = GamepadConfig::parse(&written).unwrap();
    let m1 = KeyId::from_name("M1").unwrap();
    let a = KeyId::from_name("A").unwrap();
    assert_eq!(parsed.keys.row(m1).target, KeyTarget::Remap(a));
    assert_eq!(parsed.keys.row(m1).turbo_enable, TurboEnable::Press);
    assert_eq!(parsed.keys.row(m1).turbo_freq, 15);
}

#[test]
fn set_forceadapt_updates_adapter_and_optional_travel() {
    let mut tr = FakeTransport::new();
    let led = vec![0xBBu8; LED_BLOB_LEN];
    setup_slot_edit(&mut tr, FACTORY_V30, &led);

    let params = ForceAdaptParams {
        pos: Some(120),
        ..Default::default()
    };
    let msg = set_forceadapt(&mut tr, 1, "L", "lock", &params, Some(12), Some(230)).unwrap();
    assert!(msg.contains("左 扳机"), "{msg}");

    let written = extract_written_config(&tr);
    let parsed = GamepadConfig::parse(&written).unwrap();
    assert_eq!(parsed.left_forceadapt.mode(), Ok(AdapterMode::Lock));
    assert_eq!(parsed.left_forceadapt.params()[0], 120);
    assert_eq!(parsed.left_trigger.zero, 12);
    assert_eq!(parsed.left_trigger.end, 230);
    assert_eq!(parsed.right_forceadapt.mode(), Ok(AdapterMode::Normal));

    // 参数非法前置拒绝
    let mut empty_tr = FakeTransport::new();
    let bad = ForceAdaptParams {
        pos: Some(5),
        ..Default::default()
    };
    let err = set_forceadapt(&mut empty_tr, 0, "L", "lock", &bad, None, None).unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
    assert!(empty_tr.sent().is_empty());
}

#[test]
fn upsert_and_delete_macro_round_trip() {
    let mut tr = FakeTransport::new();
    let led = vec![0xCCu8; LED_BLOB_LEN];
    setup_slot_edit(&mut tr, FACTORY_V30, &led);

    let actions = vec![
        MacroActionPayload {
            delay_ms: 0,
            key: "A".into(),
            event: "press".into(),
        },
        MacroActionPayload {
            delay_ms: 100,
            key: "A".into(),
            event: "release".into(),
        },
    ];
    upsert_macro(&mut tr, 0, "M1", "press", &actions, Some(true)).unwrap();
    let written = extract_written_config(&tr);
    let parsed = GamepadConfig::parse(&written).unwrap();
    let m1 = KeyId::from_name("M1").unwrap();
    assert_eq!(parsed.keys.row(m1).target, KeyTarget::Macro);
    assert_eq!(parsed.macros.macros().len(), 1);
    assert_eq!(parsed.macros.macros()[0].actions[1].t_ms, 100);

    // 删除该宏
    let mut tr2 = FakeTransport::new();
    setup_slot_edit(&mut tr2, &written, &led);
    delete_macro(&mut tr2, 0, "M1").unwrap();
    let written2 = extract_written_config(&tr2);
    let parsed2 = GamepadConfig::parse(&written2).unwrap();
    assert!(parsed2.macros.macros().is_empty());

    // 删除不存在的宏报错 NotFound
    let mut tr3 = FakeTransport::new();
    tr3.react(CMD_READ_CONFIG_BLOB, config_parcel_replies(FACTORY_V30));
    tr3.react(CMD_READ_LED_BLOB, led_parcel_replies(&led));
    let err = delete_macro(&mut tr3, 0, "M1").unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::NotFound);
}

#[test]
fn export_and_import_fdgprofile_preserve_led_and_validate_header() {
    let mut tr = FakeTransport::new();
    tr.react(CMD_READ_CONFIG_BLOB, config_parcel_replies(FACTORY_V30));
    let exported = export_fdgprofile_bytes(&mut tr, 0).unwrap();
    assert_eq!(exported, FACTORY_V30);

    // 非法长度/头部前置拒绝
    let mut bad_tr = FakeTransport::new();
    let err = import_fdgprofile_bytes(&mut bad_tr, 0, &[0x00, 0x03, 0x00]).unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
    assert!(bad_tr.sent().is_empty());

    // 导入回写保留 LED
    let mut tr_imp = FakeTransport::new();
    let led = vec![0x5Au8; LED_BLOB_LEN];
    tr_imp.react(CMD_READ_LED_BLOB, led_parcel_replies(&led));
    let mut cfg_acks = write_ack_frames(79, CMD_WRITE_CONFIG_START);
    tr_imp.react(CMD_WRITE_CONFIG_START, [cfg_acks.remove(0)]);
    for ack in cfg_acks {
        tr_imp.react(CMD_WRITE_CONFIG_DATA, [ack]);
    }
    let mut led_acks = write_ack_frames(50, CMD_WRITE_LED_START);
    tr_imp.react(CMD_WRITE_LED_START, [led_acks.remove(0)]);
    for ack in led_acks {
        tr_imp.react(CMD_WRITE_LED_DATA, [ack]);
    }

    let msg = import_fdgprofile_bytes(&mut tr_imp, 2, FACTORY_V30).unwrap();
    assert!(msg.contains("v3.0(790 B)"), "{msg}");
    assert_eq!(extract_written_config(&tr_imp), FACTORY_V30);
    let written_led: Vec<u8> = tr_imp
        .sent()
        .iter()
        .filter(|f| f.len() == 14 && f[1] == CMD_WRITE_LED_DATA)
        .flat_map(|f| f[2..12].iter().copied())
        .collect();
    assert_eq!(written_led, led);
}

#[test]
fn set_keymap_entry_accepts_km_alias() {
    use lfd_station_device::config_slot::set_keymap_entry;

    let led = vec![0u8; LED_BLOB_LEN];
    let mut tr = FakeTransport::new();
    setup_slot_edit(&mut tr, FACTORY_V30, &led);
    set_keymap_entry(&mut tr, 0, "M1", "km", None, None).unwrap();
    let written = extract_written_config(&tr);
    let parsed = GamepadConfig::parse(&written).unwrap();
    let m1 = KeyId::from_name("M1").unwrap();
    assert_eq!(parsed.keys.row(m1).target, KeyTarget::KeyboardMouse);
}

#[test]
fn set_stick_config_updates_preset_and_custom_curves() {
    use lfd_station_device::config_slot::set_stick_config;
    use lfd_station_protocol::gamepad_config::StickCurve;

    let led = vec![0u8; LED_BLOB_LEN];

    // 预设曲线
    let mut tr = FakeTransport::new();
    setup_slot_edit(&mut tr, FACTORY_V30, &led);
    let msg = set_stick_config(&mut tr, 0, "left", "slow", 6, 125, 0, 0, 0, 0).unwrap();
    assert!(msg.contains("尚未保存到 flash"), "{msg}");
    let parsed = GamepadConfig::parse(&extract_written_config(&tr)).unwrap();
    assert_eq!(parsed.left_stick.curve, StickCurve::Slow);
    assert_eq!(parsed.left_stick.dead_zone, 6);
    assert_eq!(parsed.left_stick.end, 125);

    // 自定义曲线
    let mut tr2 = FakeTransport::new();
    setup_slot_edit(&mut tr2, FACTORY_V30, &led);
    set_stick_config(&mut tr2, 0, "R", "custom", 4, 120, 20, 35, 80, 95).unwrap();
    let parsed2 = GamepadConfig::parse(&extract_written_config(&tr2)).unwrap();
    assert_eq!(parsed2.right_stick.curve, StickCurve::Custom);
    assert_eq!(parsed2.right_stick.dead_zone, 4);
    assert_eq!(parsed2.right_stick.p1x, 20);
    assert_eq!(parsed2.right_stick.p1y, 35);
    assert_eq!(parsed2.right_stick.p2x, 80);
    assert_eq!(parsed2.right_stick.p2y, 95);
    assert_eq!(parsed2.right_stick.end, 120);

    // 参数越界(>127)前置拒绝
    let mut bad_tr = FakeTransport::new();
    let err = set_stick_config(&mut bad_tr, 0, "L", "default", 128, 127, 0, 0, 0, 0).unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
    assert!(bad_tr.sent().is_empty());
}

#[test]
fn set_motion_config_updates_motion_fields() {
    use lfd_station_device::config_slot::set_motion_config;
    use lfd_station_protocol::gamepad_config::{MotionEnableType, MotionMapType, MotionUseMode};

    let led = vec![0u8; LED_BLOB_LEN];
    let mut tr = FakeTransport::new();
    setup_slot_edit(&mut tr, FACTORY_V30, &led);
    let msg = set_motion_config(&mut tr, 0, "right_stick", 12, 13, "press", 5, 40, "fps").unwrap();
    assert!(msg.contains("尚未保存到 flash"), "{msg}");
    let parsed = GamepadConfig::parse(&extract_written_config(&tr)).unwrap();
    assert_eq!(parsed.motion.map_type, MotionMapType::RightStick);
    assert_eq!(parsed.motion.enable_key1, 12);
    assert_eq!(parsed.motion.enable_key2, 13);
    assert_eq!(parsed.motion.enable_type, MotionEnableType::Press);
    assert_eq!(parsed.motion.dead_zone, 5);
    assert_eq!(parsed.motion.sensitivity, 40);
    assert_eq!(parsed.motion.use_mode, MotionUseMode::Fps);
}

#[test]
fn set_grip_vibration_updates_motors_and_validates_scale() {
    use lfd_station_device::config_slot::set_grip_vibration;

    let led = vec![0u8; LED_BLOB_LEN];
    let mut tr = FakeTransport::new();
    setup_slot_edit(&mut tr, FACTORY_V30, &led);
    let msg = set_grip_vibration(&mut tr, 0, true, 75, 50, Some(true), Some(false)).unwrap();
    assert!(msg.contains("尚未保存到 flash"), "{msg}");
    let parsed = GamepadConfig::parse(&extract_written_config(&tr)).unwrap();
    assert!(parsed.vibration.enabled);
    assert!(parsed.vibration.left.enabled);
    assert_eq!(parsed.vibration.left.scale, 75);
    assert!(!parsed.vibration.right.enabled);
    assert_eq!(parsed.vibration.right.scale, 50);

    // 越界(>100)前置拒绝
    let mut bad_tr = FakeTransport::new();
    let err = set_grip_vibration(&mut bad_tr, 0, true, 101, 50, None, None).unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
    assert!(bad_tr.sent().is_empty());
}

#[test]
fn set_adc_calibration_sends_fire_and_forget_frames() {
    use lfd_station_device::config_slot::set_adc_calibration;

    let mut tr = FakeTransport::new();
    let msg_open = set_adc_calibration(&mut tr, true).unwrap();
    assert!(msg_open.contains("05 E2 01"), "{msg_open}");
    let msg_close = set_adc_calibration(&mut tr, false).unwrap();
    assert!(msg_close.contains("05 E2 02"), "{msg_close}");
    assert_eq!(
        tr.sent(),
        &[
            vec![0x05, 0xe2, 0x01, 0, 0, 0, 0, 0, 0, 0, 0, 0],
            vec![0x05, 0xe2, 0x02, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        ]
    );
}

#[test]
fn query_module_versions_parses_05_f5_01_reply() {
    use lfd_station_device::config_slot::query_module_versions;
    use lfd_station_protocol::command::{CMD_MODULE_VERSIONS, MODULE_VERSIONS_SUB};

    let raw = [0x03, 0x09, 0x01, 0x13, 0x04, 0x01, 0x80, 0x80, 0x00, 0x00];
    let mut reply = vec![0u8; 32];
    reply[0] = 0x04;
    reply[3] = CMD_MODULE_VERSIONS;
    reply[4] = MODULE_VERSIONS_SUB;
    reply[5..15].copy_from_slice(&raw);

    let mut tr = FakeTransport::new();
    tr.react(CMD_MODULE_VERSIONS, [reply]);
    let mv = query_module_versions(&mut tr).unwrap();
    assert_eq!(mv.trigger.as_deref(), Some("0.3.0.9"));
    assert_eq!(mv.screen.as_deref(), Some("0.1.1.3"));
    assert_eq!(mv.switch.as_deref(), Some("0.4.0.1"));
    assert_eq!(mv.adc.as_deref(), Some("0.128.8.0"));
    assert_eq!(mv.nearlink, None);
    assert_eq!(mv.raw_hex, "03090113040180800000");
    assert_eq!(
        tr.sent(),
        &[vec![0x05, 0xf5, 0x01, 0, 0, 0, 0, 0, 0, 0, 0, 0]]
    );
}
