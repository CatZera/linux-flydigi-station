//! `keymap show`/`keymap set` CLI 接缝测试:FakeTransport 脚本化读(EB)
//! 与写 ack,断言渲染文本、写帧字节与 --yes 门禁(照 forceadapt_cli 先例)。

mod common;

use common::write_acks;
use lfd_station_protocol::keymap::{KEY_TABLE_OFFSET, KeyId, KeyTarget, TurboEnable};
use lfd_stationctl::config::parse_slot_only_args;
use lfd_stationctl::keymap::{
    KeymapSetRequest, TurboSpec, keymap_usage, parse_keymap_set_args, run_keymap_set,
    run_keymap_show,
};
use lfd_stationctl::transport::FakeTransport;

fn parcel_frames(blob: &[u8], echo: u8, base: u8) -> Vec<Vec<u8>> {
    blob.chunks(10)
        .enumerate()
        .map(|(i, chunk)| {
            let mut frame = vec![0u8; 32];
            frame[0] = 0x04;
            frame[1] = 0xff;
            frame[2] = 0xf0;
            frame[3] = base + i as u8;
            frame[5..5 + chunk.len()].copy_from_slice(chunk);
            frame[15] = echo;
            frame
        })
        .collect()
}

/// 键表某键行首偏移(13 + id × 3)。
fn row_of(id: u8) -> usize {
    KEY_TABLE_OFFSET + id as usize * 3
}

/// 设备当前状态:32 键全 identity(0xFF)+ 关连发;protoVersion v3.0。
fn identity_blob() -> Vec<u8> {
    let mut blob = vec![0u8; 790];
    blob[1] = 0x03;
    for id in 0u8..32 {
        blob[row_of(id)] = 0xFF;
    }
    blob
}

/// 手工布出五种形态的行(与实现独立,按布局文档逐字节写):
/// C→重映射上、M1→宏、Z→键鼠、A→按住连发、B→点击连发、Y→连发字节
/// 开着但频率 0(未激活)。
fn showcase_blob() -> Vec<u8> {
    let mut blob = identity_blob();
    blob[row_of(16)] = 0x00; // C(id 16)→ 重映射到 上(id 0)
    blob[row_of(18)] = 0x20; // M1 → 宏
    blob[row_of(17)] = 0xFE; // Z → 键鼠
    blob[row_of(4)] = 0x04; // A → 本体(自身 id 形式)+ 按住连发
    blob[row_of(4) + 1] = 1;
    blob[row_of(4) + 2] = 12;
    blob[row_of(5)] = 0x05; // B → 本体 + 点击连发
    blob[row_of(5) + 1] = 2;
    blob[row_of(5) + 2] = 8;
    blob[row_of(8)] = 0x08; // Y → enable=1 但频率 0(未激活)
    blob[row_of(8) + 1] = 1;
    blob
}

fn current_led() -> Vec<u8> {
    vec![0x11u8; 500]
}

fn script_led_read(fake: &mut FakeTransport) {
    fake.react(229, parcel_frames(&current_led(), 229, 0));
}

/// 从写帧重组 790B config blob(config 数据帧:05 22 <10B> A0 <idx>)。
fn reassemble_written(sent: &[Vec<u8>]) -> Vec<u8> {
    let mut written = vec![0u8; 790];
    for f in sent {
        if f[1] == 0x22 {
            let idx = f[13] as usize;
            written[idx * 10..idx * 10 + 10].copy_from_slice(&f[2..12]);
        }
    }
    written
}

#[test]
fn set_without_yes_only_shows_diff() {
    let mut fake = FakeTransport::new();
    fake.react(235, parcel_frames(&identity_blob(), 235, 0));
    script_led_read(&mut fake);

    let out = run_keymap_set(
        &mut fake,
        &KeymapSetRequest {
            slot: 0,
            key: KeyId::from_index(16).unwrap(), // C
            target: KeyTarget::Remap(KeyId::from_index(0).unwrap()), // → 上
            turbo: None,
            yes: false,
        },
    )
    .expect("无 --yes 是展示不是错误");

    assert!(out.contains("差异"), "要展示 diff:\n{out}");
    assert!(out.contains("--yes"), "要指明加 --yes 才写:\n{out}");
    let cmds: Vec<u8> = fake.sent().iter().map(|f| f[1]).collect();
    assert!(
        cmds.iter().all(|&c| c == 0xeb || c == 0xe5),
        "不得发出任何写帧,实际 {cmds:?}"
    );
}

#[test]
fn set_with_yes_writes_only_that_key_row() {
    let mut fake = FakeTransport::new();
    fake.react(235, parcel_frames(&identity_blob(), 235, 0));
    script_led_read(&mut fake);
    fake.react(234, write_acks(234, 79));
    fake.react(231, write_acks(231, 50));

    let out = run_keymap_set(
        &mut fake,
        &KeymapSetRequest {
            slot: 0,
            key: KeyId::from_index(16).unwrap(), // C
            target: KeyTarget::Remap(KeyId::from_index(0).unwrap()), // → 上
            turbo: None,
            yes: true,
        },
    )
    .expect("--yes 应完成写入");

    assert!(out.contains("断电"), "断电丢失文案必须在:\n{out}");

    // 从写帧重组 config blob,断言只有 C 的 3 字节行变化
    let written = reassemble_written(fake.sent());
    assert!(
        fake.sent().iter().any(|f| f[1] == 0xea),
        "config start 帧必须发出"
    );
    let orig = identity_blob();
    let changed: Vec<usize> = (0..790).filter(|&i| written[i] != orig[i]).collect();
    assert!(
        changed
            .iter()
            .all(|&i| (row_of(16)..row_of(16) + 3).contains(&i)),
        "只允许 C 键行变化,实际 {changed:?}"
    );
    assert_eq!(written[row_of(16)], 0x00, "C 的 target = 上(id 0)");
}

#[test]
fn set_identity_with_turbo_rewrites_target_to_own_id() {
    let mut fake = FakeTransport::new();
    fake.react(235, parcel_frames(&identity_blob(), 235, 0));
    script_led_read(&mut fake);
    fake.react(234, write_acks(234, 79));
    fake.react(231, write_acks(231, 50));

    run_keymap_set(
        &mut fake,
        &KeymapSetRequest {
            slot: 0,
            key: KeyId::from_index(4).unwrap(), // A
            target: KeyTarget::Identity,
            turbo: Some(TurboSpec::On {
                enable: TurboEnable::Press,
                freq: 5,
            }),
            yes: true,
        },
    )
    .expect("--yes 应完成写入");

    // 参考实现纪律:0xFF 形式的 identity 开连发时,target 改写为自身 id
    let written = reassemble_written(fake.sent());
    assert_eq!(
        &written[row_of(4)..row_of(4) + 3],
        &[0x04, 0x01, 0x05],
        "A 行应为(自身 id, press, freq 5)"
    );
    let orig = identity_blob();
    let changed: Vec<usize> = (0..790).filter(|&i| written[i] != orig[i]).collect();
    assert!(
        changed
            .iter()
            .all(|&i| (row_of(4)..row_of(4) + 3).contains(&i)),
        "只允许 A 键行变化,实际 {changed:?}"
    );
}

#[test]
fn set_turbo_off_preserves_the_frequency_byte() {
    let mut fake = FakeTransport::new();
    let mut blob = identity_blob();
    blob[row_of(4)] = 0x04; // A 现状:自身 id + 按住连发 频率 12
    blob[row_of(4) + 1] = 1;
    blob[row_of(4) + 2] = 12;
    fake.react(235, parcel_frames(&blob, 235, 0));
    script_led_read(&mut fake);
    fake.react(234, write_acks(234, 79));
    fake.react(231, write_acks(231, 50));

    run_keymap_set(
        &mut fake,
        &KeymapSetRequest {
            slot: 0,
            key: KeyId::from_index(4).unwrap(),
            target: KeyTarget::Identity,
            turbo: Some(TurboSpec::Off),
            yes: true,
        },
    )
    .expect("--yes 应完成写入");

    let written = reassemble_written(fake.sent());
    // 关连发:enable 写 0,频率字节保留(参考实现 .close 分支同样保留)
    assert_eq!(
        &written[row_of(4)..row_of(4) + 3],
        &[0xFF, 0x00, 0x0c],
        "A 行应为(identity 0xFF, off, freq 保留 12)"
    );
}

#[test]
fn set_to_current_state_is_a_noop() {
    let mut fake = FakeTransport::new();
    fake.react(235, parcel_frames(&identity_blob(), 235, 0));
    script_led_read(&mut fake);

    let out = run_keymap_set(
        &mut fake,
        &KeymapSetRequest {
            slot: 0,
            key: KeyId::from_index(4).unwrap(), // A 已是 identity
            target: KeyTarget::Identity,
            turbo: None,
            yes: true,
        },
    )
    .expect("no-op 不是错误");

    assert!(
        out.contains("一致") || out.contains("无需"),
        "no-op 要说清:\n{out}"
    );
    let sent = fake.sent();
    assert!(
        sent.iter().all(|f| f[1] == 0xeb || f[1] == 0xe5),
        "no-op 不得写"
    );
}

#[test]
fn arg_parsing_rejects_bad_input_before_any_frame() {
    let cases: Vec<&[&str]> = vec![
        &["set", "Q", "A"],                                         // 未知键名
        &["set", "32", "A"],                                        // 键 id 越界
        &["set", "A", "foo"],                                       // 未知目标
        &["set", "A"],                                              // 缺目标
        &["set", "A", "macro", "--turbo", "wobble", "--freq", "5"], // turbo 值不认识
        &["set", "A", "macro", "--turbo", "press"],                 // press 缺 --freq
        &["set", "A", "macro", "--turbo", "press", "--freq", "0"],  // 频率 0 = 不激活
        &["set", "A", "macro", "--freq", "5"],                      // --freq 没跟 --turbo
        &["set", "A", "macro", "--turbo", "off", "--freq", "5"],    // off 不需要 --freq
        &["set", "A", "macro", "--slot", "9"],                      // 槽越界
        &["set", "A", "macro", "--wat"],                            // 未知选项
        &["bogus"],                                                 // 开头不是 set
    ];
    for args in cases {
        let owned: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        let err = parse_keymap_set_args(&owned).expect_err(&format!("必须拒绝:{args:?}"));
        assert!(!err.is_empty());
    }

    // 合法解析:键名/键 id、目标别名、--turbo 组合、--yes/--slot 就位
    let ok = parse_keymap_set_args(&[
        "set".to_string(),
        "C".to_string(),
        "0".to_string(), // 数字目标 = 重映射到 上(id 0)
        "--turbo".to_string(),
        "press".to_string(),
        "--freq".to_string(),
        "5".to_string(),
        "--slot".to_string(),
        "2".to_string(),
        "--yes".to_string(),
    ])
    .expect("合法参数应解析");
    assert_eq!(
        ok,
        KeymapSetRequest {
            slot: 2,
            key: KeyId::from_index(16).unwrap(),
            target: KeyTarget::Remap(KeyId::from_index(0).unwrap()),
            turbo: Some(TurboSpec::On {
                enable: TurboEnable::Press,
                freq: 5
            }),
            yes: true,
        }
    );

    // 中文别名与 off 形态
    let km =
        parse_keymap_set_args(&["set".into(), "Z".into(), "键鼠".into()]).expect("键鼠别名应解析");
    assert_eq!(km.target, KeyTarget::KeyboardMouse);
    let off = parse_keymap_set_args(&[
        "set".into(),
        "A".into(),
        "identity".into(),
        "--turbo".into(),
        "off".into(),
    ])
    .expect("off 不需要 --freq");
    assert_eq!(off.turbo, Some(TurboSpec::Off));
}

#[test]
fn show_renders_all_key_targets_and_turbo_states() {
    let mut fake = FakeTransport::new();
    fake.react(235, parcel_frames(&showcase_blob(), 235, 0));

    let out = run_keymap_show(&mut fake, 0).expect("show 应成功");

    // 32 键全渲染:首键与末键都要在场
    assert!(out.contains("上(id 0)"), "首键要在:\n{out}");
    assert!(out.contains("key31(id 31)"), "末键要在:\n{out}");
    // 五种 target 语义
    assert!(out.contains("本体"), "identity 行:\n{out}");
    assert!(out.contains("重映射到 上(id 0)"), "重映射行:\n{out}");
    assert!(out.contains("宏"), "宏行:\n{out}");
    assert!(out.contains("键鼠"), "键鼠行:\n{out}");
    // 连发三态
    assert!(out.contains("按住"), "press 连发:\n{out}");
    assert!(out.contains("频率 12"), "A 的频率:\n{out}");
    assert!(out.contains("点击"), "click 连发:\n{out}");
    assert!(out.contains("频率 8"), "B 的频率:\n{out}");
    assert!(
        out.contains("未激活"),
        "频率 0 的 enable 字节要如实标注:\n{out}"
    );
}

/// `keymap --help`:show/set 用法与危险分级文案(照 config_usage 先例把
/// 帮助钉成契约——config 写 = 需确认、无 --yes 只看 diff、断电丢失、
/// flash 保存二次确认;目标四语义与连发三态都要在场)。
#[test]
fn usage_documents_show_set_and_danger_levels() {
    let usage = keymap_usage();
    for expected in [
        "keymap show",
        "keymap set",
        "identity",
        "重映射",
        "macro",
        "keymouse",
        "--turbo",
        "--freq",
        "off",
        "--yes",
        "diff",
        "危险分级",
        "需确认",
        "断电",
        "二次确认",
    ] {
        assert!(usage.contains(expected), "帮助缺少 {expected:?}:\n{usage}");
    }
}

#[test]
fn show_slot_args_accept_positional_or_flag() {
    // show 的槽位形态:[] → 0、[槽] 位置参数、--slot N;越界/重复拒绝
    let owned = |args: &[&str]| -> Vec<String> { args.iter().map(|s| s.to_string()).collect() };
    assert_eq!(parse_slot_only_args(&owned(&[])).unwrap(), 0);
    assert_eq!(parse_slot_only_args(&owned(&["3"])).unwrap(), 3);
    assert_eq!(parse_slot_only_args(&owned(&["--slot", "2"])).unwrap(), 2);
    assert!(parse_slot_only_args(&owned(&["9"])).is_err());
    assert!(parse_slot_only_args(&owned(&["--slot", "9"])).is_err());
    assert!(
        parse_slot_only_args(&owned(&["1", "2"])).is_err(),
        "第二个位置参数必须拒绝"
    );
    assert!(parse_slot_only_args(&owned(&["--wat"])).is_err());
}
