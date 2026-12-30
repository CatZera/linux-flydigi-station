use std::ffi::OsString;
use std::path::PathBuf;

use lfd_station_protocol::ipc::{
    ConfigExportPayload, ConfigListPayload, ConfigSnapshotPayload, InfoPayload, KeyMappingPayload,
    LcdStatusPayload, LiveInputFrame, LiveInputPayload, MacroActionPayload, MacroPayload,
    MessagePayload, ModeReportPayload, ModuleVersionsPayload, MotionPayload, MotorPayload,
    ProfileSlotInfo, Request, Response, StatusV1Payload, StickPayload, TriggerSidePayload,
    VibrationPayload, socket_path_for,
};

#[test]
fn socket_path_prefers_xdg_and_falls_back_to_tmp() {
    assert_eq!(
        socket_path_for(Some(OsString::from("/run/user/1000")), 1000),
        PathBuf::from("/run/user/1000/lfd-station.sock")
    );
    assert_eq!(
        socket_path_for(None, 1000),
        PathBuf::from("/tmp/lfd-station-1000.sock")
    );
}

#[test]
fn parses_all_nine_existing_commands() {
    assert_eq!(Request::parse(r#"{"type":"status"}"#).unwrap(), Request::Status);
    assert_eq!(Request::parse(r#"{"type":"info"}"#).unwrap(), Request::Info);
    assert_eq!(
        Request::parse(r#"{"type":"sleep_set","minutes":15}"#).unwrap(),
        Request::SleepSet { minutes: 15 }
    );
    assert_eq!(
        Request::parse(r#"{"type":"lcd_status"}"#).unwrap(),
        Request::LcdStatus
    );
    assert_eq!(
        Request::parse(r#"{"type":"lcd_cancel"}"#).unwrap(),
        Request::LcdCancel
    );
    assert_eq!(
        Request::parse(r#"{"type":"lcd_upload","path":"/tmp/a.png"}"#).unwrap(),
        Request::LcdUpload {
            path: "/tmp/a.png".into()
        }
    );
    assert_eq!(
        Request::parse(r#"{"type":"mode"}"#).unwrap(),
        Request::Mode { target: None }
    );
    assert_eq!(
        Request::parse(r#"{"type":"mode","target":"dinput"}"#).unwrap(),
        Request::Mode {
            target: Some("dinput".into())
        }
    );
    assert_eq!(
        Request::parse(
            r##"{"type":"led","preset":"on","colors":["#ff0000"],"speed":30,"brightness":80,"slot":2}"##
        )
        .unwrap(),
        Request::Led {
            preset: "on".into(),
            colors: vec!["#ff0000".into()],
            speed: Some(30),
            brightness: Some(80),
            slot: Some(2),
        }
    );
    assert_eq!(
        Request::parse(r#"{"type":"led","preset":"off"}"#).unwrap(),
        Request::Led {
            preset: "off".into(),
            colors: vec![],
            speed: None,
            brightness: None,
            slot: None,
        }
    );
    assert_eq!(
        Request::parse(r#"{"type":"rumble","left":200,"right":100,"duration_ms":300}"#).unwrap(),
        Request::Rumble {
            left: 200,
            right: 100,
            duration_ms: Some(300),
        }
    );
    assert_eq!(
        Request::parse(r#"{"type":"rumble","left":10,"right":20}"#).unwrap(),
        Request::Rumble {
            left: 10,
            right: 20,
            duration_ms: None,
        }
    );
}

#[test]
fn parses_m1_profile_commands() {
    assert_eq!(
        Request::parse(r#"{"type":"config_list"}"#).unwrap(),
        Request::ConfigList
    );
    assert_eq!(
        Request::parse(r#"{"type":"config_use","slot":3}"#).unwrap(),
        Request::ConfigUse { slot: 3 }
    );
    assert_eq!(
        Request::parse(r#"{"type":"config_title","slot":0,"title":"Apex"}"#).unwrap(),
        Request::ConfigTitle {
            slot: 0,
            title: "Apex".into()
        }
    );
    assert_eq!(
        Request::parse(r#"{"type":"config_save","slot":0}"#).unwrap(),
        Request::ConfigSave { slot: 0 }
    );
    assert_eq!(
        Request::parse(r#"{"type":"config_reset","slot":7}"#).unwrap(),
        Request::ConfigReset { slot: 7 }
    );
}

#[test]
fn rejects_invalid_requests_with_clear_chinese_errors() {
    // mode xinput refused
    let err = Request::parse(r#"{"type":"mode","target":"xinput"}"#).unwrap_err();
    assert!(err.contains("lfd-stationctl mode xinput"), "{err}");

    // mode bad target refused
    let err = Request::parse(r#"{"type":"mode","target":"switch"}"#).unwrap_err();
    assert!(err.contains("dinput"), "{err}");

    // unknown type
    let err = Request::parse(r#"{"type":"disco"}"#).unwrap_err();
    assert!(err.contains("未知请求类型"), "{err}");

    // missing type
    let err = Request::parse("{}").unwrap_err();
    assert!(err.contains("type"), "{err}");

    // bad JSON / trailing garbage
    assert!(Request::parse("not json").is_err());
    assert!(Request::parse(r#"{"type":"status"} extra"#).is_err());

    // out-of-range fields
    assert!(Request::parse(r#"{"type":"sleep_set","minutes":256}"#).is_err());
    assert!(Request::parse(r#"{"type":"sleep_set","minutes":-1}"#).is_err());
    assert!(Request::parse(r#"{"type":"rumble","left":256,"right":0}"#).is_err());
    assert!(Request::parse(r#"{"type":"config_use","slot":8}"#).is_err());
    assert!(
        Request::parse(r#"{"type":"config_title","slot":0,"title":"12345678901"}"#).is_err()
    );
}

#[test]
fn response_to_line_and_payload_structs_serialize_cleanly() {
    let ok = Response::Ok(serde_json::json!({ "schema": 1 }));
    assert_eq!(ok.to_line(), "{\"ok\":true,\"data\":{\"schema\":1}}\n");

    let err = Response::Err("设备不在位".into());
    assert_eq!(err.to_line(), "{\"ok\":false,\"error\":\"设备不在位\"}\n");

    // Verify typed payload structs serialize cleanly
    let status = StatusV1Payload {
        schema: 1,
        version: "0.1.0".into(),
        device_present: false,
        connection: None,
        battery_level: None,
        battery_charging: None,
        firmware: None,
        cpu_type: None,
        relay_hz: 0,
        imu_streaming: false,
    };
    let line = Response::ok_payload(&status).to_line();
    assert!(line.contains("\"device_present\":false"), "{line}");

    let info = InfoPayload {
        device_type: 84,
        connection: 1,
        battery_level: 5,
        battery_charging: false,
        firmware: "6.8.3.6".into(),
        cpu_type: 2,
    };
    assert!(Response::ok_payload(&info).to_line().contains("\"firmware\":\"6.8.3.6\""));

    let mode = ModeReportPayload {
        mode: "dinput".into(),
        reason: "present".into(),
        hint: "ok".into(),
        can_switch_back: false,
    };
    assert!(Response::ok_payload(&mode).to_line().contains("\"mode\":\"dinput\""));

    let lcd = LcdStatusPayload {
        active: false,
        state: "idle".into(),
        frame: 0,
        frames_total: 0,
        packet: 0,
        packets_total: 0,
        step: "idle".into(),
        error: None,
    };
    assert!(Response::ok_payload(&lcd).to_line().contains("\"state\":\"idle\""));

    let msg = MessagePayload {
        message: "ok".into(),
    };
    assert!(Response::ok_payload(&msg).to_line().contains("\"message\":\"ok\""));

    let list = ConfigListPayload {
        active_slot: Some(0),
        restored_active_slot: true,
        slots: vec![ProfileSlotInfo {
            slot: 0,
            kind: "gamepad".into(),
            title: Some("Default".into()),
            active: true,
        }],
        note: "ok".into(),
    };
    assert!(Response::ok_payload(&list).to_line().contains("\"active_slot\":0"));
}

#[test]
fn parses_m2_config_verbs_and_validates_slots() {
    assert_eq!(
        Request::parse(r#"{"type":"config_read","slot":2}"#).unwrap(),
        Request::ConfigRead { slot: 2 }
    );
    assert_eq!(
        Request::parse(
            r#"{"type":"keymap_set","slot":0,"key":"M1","target":"A","turbo_enable":"press","turbo_freq":15}"#
        )
        .unwrap(),
        Request::KeymapSet {
            slot: 0,
            key: "M1".into(),
            target: "A".into(),
            turbo_enable: Some("press".into()),
            turbo_freq: Some(15),
        }
    );
    assert_eq!(
        Request::parse(
            r#"{"type":"force_adapt_set","slot":1,"side":"L","mode":"lock","pos":100,"zero":5,"end":240}"#
        )
        .unwrap(),
        Request::ForceAdaptSet {
            slot: 1,
            side: "L".into(),
            mode: "lock".into(),
            start: None,
            damping: None,
            start_force: None,
            strength: None,
            freq: None,
            stroke: None,
            resistance: None,
            pos: Some(100),
            scale: None,
            block: None,
            out: None,
            zero: Some(5),
            end: Some(240),
        }
    );
    assert_eq!(
        Request::parse(
            r#"{"type":"macro_write","slot":0,"bind_key":"M1","enable":"press","actions":[{"delay_ms":0,"key":"A","event":"press"},{"delay_ms":100,"key":"A","event":"release"}],"bind_keymap":true}"#
        )
        .unwrap(),
        Request::MacroWrite {
            slot: 0,
            bind_key: "M1".into(),
            enable: "press".into(),
            actions: vec![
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
            ],
            bind_keymap: Some(true),
        }
    );
    assert_eq!(
        Request::parse(r#"{"type":"macro_delete","slot":0,"bind_key":"M1"}"#).unwrap(),
        Request::MacroDelete {
            slot: 0,
            bind_key: "M1".into(),
        }
    );
    assert_eq!(
        Request::parse(r#"{"type":"config_export","slot":3}"#).unwrap(),
        Request::ConfigExport { slot: 3 }
    );
    assert_eq!(
        Request::parse(r#"{"type":"config_import","slot":4,"blob_hex":"0003"}"#).unwrap(),
        Request::ConfigImport {
            slot: 4,
            blob_hex: "0003".into(),
        }
    );

    for bad in [
        r#"{"type":"config_read","slot":8}"#,
        r#"{"type":"keymap_set","slot":8,"key":"A","target":"B"}"#,
        r#"{"type":"force_adapt_set","slot":8,"side":"L","mode":"normal"}"#,
        r#"{"type":"macro_write","slot":8,"bind_key":"M1","enable":"press","actions":[]}"#,
        r#"{"type":"macro_delete","slot":8,"bind_key":"M1"}"#,
        r#"{"type":"config_export","slot":8}"#,
        r#"{"type":"config_import","slot":8,"blob_hex":"0003"}"#,
    ] {
        assert!(Request::parse(bad).is_err(), "slot=8 应被拒绝: {bad}");
    }
}

#[test]
fn m2_payloads_round_trip_through_response_envelope() {
    let snap = ConfigSnapshotPayload {
        slot: 0,
        proto_version: "3.0".into(),
        data_version: 4,
        title: "常规游戏配置".into(),
        keys: vec![KeyMappingPayload {
            key: "A".into(),
            key_id: 4,
            mode: "identity".into(),
            target: "A".into(),
            turbo_enable: None,
            turbo_freq: None,
        }],
        left_stick: StickPayload {
            curve: "default".into(),
            dead_zone: 0,
            p1x: 15,
            p1y: 23,
            p2x: 127,
            p2y: 127,
            end: 127,
        },
        right_stick: StickPayload {
            curve: "quick".into(),
            dead_zone: 0,
            p1x: 64,
            p1y: 96,
            p2x: 127,
            p2y: 127,
            end: 127,
        },
        left_trigger: TriggerSidePayload {
            zero: 0,
            end: 255,
            mode: "normal".into(),
            mode_type: 0,
            raw_params: vec![0, 0, 0, 0, 0],
            start: None,
            damping: None,
            start_force: None,
            strength: None,
            freq: None,
            stroke: None,
            resistance: None,
            pos: None,
            scale: None,
            block: None,
            out: None,
        },
        right_trigger: TriggerSidePayload {
            zero: 5,
            end: 240,
            mode: "lock".into(),
            mode_type: 4,
            raw_params: vec![100, 250, 1, 0, 0],
            start: None,
            damping: None,
            start_force: None,
            strength: None,
            freq: None,
            stroke: None,
            resistance: None,
            pos: Some(100),
            scale: None,
            block: None,
            out: None,
        },
        motion: MotionPayload {
            map_type: "off".into(),
            enable_key1: 12,
            enable_key2: 0,
            enable_type: "click".into(),
            dead_zone: 4,
            sensitivity: 25,
            use_mode: "fps".into(),
        },
        vibration: VibrationPayload {
            enabled: true,
            left: MotorPayload {
                enabled: true,
                min: 74,
                max: 255,
                scale: 60,
            },
            right: MotorPayload {
                enabled: true,
                min: 100,
                max: 240,
                scale: 60,
            },
        },
        macros: vec![MacroPayload {
            bind_key: "M1".into(),
            enable: "press".into(),
            total_ms: 100,
            actions: vec![MacroActionPayload {
                delay_ms: 100,
                key: "A".into(),
                event: "press".into(),
            }],
        }],
    };
    let line = Response::ok_payload(&snap).to_line();
    let parsed: ConfigSnapshotPayload = Response::parse_data(line.trim_end()).unwrap().unwrap();
    assert_eq!(parsed, snap);

    let export = ConfigExportPayload {
        slot: 0,
        layout: "v3.0".into(),
        len: 790,
        blob_hex: "0003".into(),
    };
    let line = Response::ok_payload(&export).to_line();
    let parsed_export: ConfigExportPayload =
        Response::parse_data(line.trim_end()).unwrap().unwrap();
    assert_eq!(parsed_export, export);
}

#[test]
fn parses_m3_requests_and_checks_slot_bounds() {
    assert_eq!(
        Request::parse(r#"{"type":"live_input"}"#).unwrap(),
        Request::LiveInput
    );
    assert_eq!(
        Request::parse(r#"{"type":"module_versions"}"#).unwrap(),
        Request::ModuleVersions
    );
    assert_eq!(
        Request::parse(r#"{"type":"adc_calibrate","open":true}"#).unwrap(),
        Request::AdcCalibrate { open: true }
    );
    assert_eq!(
        Request::parse(
            r#"{"type":"stick_set","slot":1,"side":"L","curve":"default","dead_zone":5,"edge":120,"p1x":30,"p1y":30,"p2x":90,"p2y":90}"#
        )
        .unwrap(),
        Request::StickSet {
            slot: 1,
            side: "L".into(),
            curve: "default".into(),
            dead_zone: 5,
            edge: 120,
            p1x: 30,
            p1y: 30,
            p2x: 90,
            p2y: 90,
        }
    );
    assert_eq!(
        Request::parse(
            r#"{"type":"motion_set","slot":2,"map_type":"right_stick","enable_key1":12,"enable_key2":0,"enable_type":"hold","dead_zone":4,"sensitivity":30,"use_mode":"fps"}"#
        )
        .unwrap(),
        Request::MotionSet {
            slot: 2,
            map_type: "right_stick".into(),
            enable_key1: 12,
            enable_key2: 0,
            enable_type: "hold".into(),
            dead_zone: 4,
            sensitivity: 30,
            use_mode: "fps".into(),
        }
    );
    assert_eq!(
        Request::parse(
            r#"{"type":"vibration_set","slot":0,"enabled":true,"left_scale":80,"right_scale":60,"left_enabled":true}"#
        )
        .unwrap(),
        Request::VibrationSet {
            slot: 0,
            enabled: true,
            left_scale: 80,
            right_scale: 60,
            left_enabled: Some(true),
            right_enabled: None,
        }
    );

    // slot > 7 越界拒绝
    assert!(
        Request::parse(
            r#"{"type":"stick_set","slot":8,"side":"L","curve":"default","dead_zone":5,"edge":120,"p1x":30,"p1y":30,"p2x":90,"p2y":90}"#
        )
        .is_err()
    );
    assert!(
        Request::parse(
            r#"{"type":"motion_set","slot":8,"map_type":"off","enable_key1":0,"enable_key2":0,"enable_type":"click","dead_zone":0,"sensitivity":0,"use_mode":"fps"}"#
        )
        .is_err()
    );
    assert!(
        Request::parse(
            r#"{"type":"vibration_set","slot":8,"enabled":true,"left_scale":80,"right_scale":60}"#
        )
        .is_err()
    );
}

#[test]
fn roundtrips_m3_payloads() {
    let live = LiveInputPayload {
        present: true,
        seq: 42,
        relay_hz: 500,
        active_node: Some("hidraw3".into()),
        last_open_error: None,
        last_uhid_error: None,
        input: Some(LiveInputFrame {
            pressed: vec!["A".into(), "M1".into()],
            left_stick: [128, 128],
            right_stick: [128, 128],
            l2: 0,
            r2: 255,
            gyro: [1, -2, 3],
            accel: [0, 100, -980],
            raw_hex: "04".repeat(32),
        }),
    };
    let line = Response::ok_payload(&live).to_line();
    let parsed_live: LiveInputPayload = Response::parse_data(line.trim_end()).unwrap().unwrap();
    assert_eq!(parsed_live, live);

    let mv = ModuleVersionsPayload {
        trigger: Some("0.3.0.9".into()),
        screen: Some("0.1.1.3".into()),
        switch: Some("0.4.0.1".into()),
        adc: Some("0.128.8.0".into()),
        nearlink: None,
        raw_hex: "03090113040180800000".into(),
    };
    let line = Response::ok_payload(&mv).to_line();
    let parsed_mv: ModuleVersionsPayload = Response::parse_data(line.trim_end()).unwrap().unwrap();
    assert_eq!(parsed_mv, mv);
}
