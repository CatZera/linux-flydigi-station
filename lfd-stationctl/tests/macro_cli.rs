//! `macro show`/`macro write` CLI 接缝测试:FakeTransport 脚本化读(EB)
//! 与写 ack,断言时间线渲染、写帧重组(只动宏区 538 字节)、--yes 门禁
//! 与"两层独立"的键表提醒(照 forceadapt_cli 先例)。

mod common;

use common::write_acks;
use lfd_station_protocol::macros::{MACRO_REGION_OFFSET, Macro};
use lfd_stationctl::macros::{
    MacroWriteRequest, load_macro_file, macro_usage, parse_macro_write_args, run_macro_show,
    run_macro_write,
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

/// 宏体第 i 个宏的起始偏移(头部 6 字节 + 槽位 × 4 字节单位)。
fn macro_base(head_units: usize) -> usize {
    MACRO_REGION_OFFSET + 6 + head_units * 4
}

/// 空宏区的 790B blob(count=0;出厂基线形态)。头部两字节 `00 03`
/// 是 v3.0 标识(读路径按它推导 79 包),不能是 0xFF。
fn empty_macro_blob() -> Vec<u8> {
    let mut blob = vec![0u8; 790];
    blob[1] = 0x03; // protoVersion v3.0
    blob[MACRO_REGION_OFFSET..MACRO_REGION_OFFSET + 538].fill(0xFF);
    blob[MACRO_REGION_OFFSET] = 0; // count = 0
    blob
}

/// 手工布一个宏(与实现独立,按布局文档逐字节写):
/// M1 绑定、enable=2(press 按住)、两步动作——0ms 按 A、100ms 松 A。
/// 头部:count=1、偏移表 [0, …];宏体:key=18、actionCount=2 LE、
/// enable=2,随后 (t u16 LE ×10ms, key, event) × 2。
fn one_macro_blob() -> Vec<u8> {
    let mut blob = empty_macro_blob();
    blob[MACRO_REGION_OFFSET] = 1; // count
    blob[MACRO_REGION_OFFSET + 1] = 0; // 宏 0 起始偏移(4 字节单位)
    let base = macro_base(0);
    blob[base] = 18; // M1
    blob[base + 1..base + 3].copy_from_slice(&2u16.to_le_bytes()); // actionCount = 2
    blob[base + 3] = 2; // enable = press
    blob[base + 4..base + 6].copy_from_slice(&0u16.to_le_bytes()); // t = 0 拍
    blob[base + 6] = 4; // A
    blob[base + 7] = 1; // 按下
    blob[base + 8..base + 10].copy_from_slice(&10u16.to_le_bytes()); // t = 10 拍 = 100ms
    blob[base + 10] = 4; // A
    blob[base + 11] = 0; // 松开
    blob
}

#[test]
fn show_renders_macro_timeline() {
    let mut fake = FakeTransport::new();
    fake.react(235, parcel_frames(&one_macro_blob(), 235, 0));

    let out = run_macro_show(&mut fake, 0).expect("show 应成功");

    assert!(out.contains("1 个宏"), "计数要在:\n{out}");
    assert!(out.contains("M1"), "绑定键要在:\n{out}");
    assert!(out.contains("按住执行"), "enable 人话:\n{out}");
    // 时间线:t_ms → 键 → 按下/松开
    assert!(out.contains("0ms"), "第一步 0ms:\n{out}");
    assert!(out.contains("100ms"), "第二步 100ms(10 拍 ×10ms):\n{out}");
    assert!(out.contains("A 按下"), "动作人话:\n{out}");
    assert!(out.contains("A 松开"), "动作人话:\n{out}");
}

#[test]
fn show_renders_empty_region() {
    let mut fake = FakeTransport::new();
    fake.react(235, parcel_frames(&empty_macro_blob(), 235, 0));

    let out = run_macro_show(&mut fake, 0).expect("空宏区也要能 show");
    assert!(
        out.contains("0 个宏") || out.contains("空"),
        "空表要说清:\n{out}"
    );
    let _ = write_acks; // 与 common 的导入对齐(部分平台 unused 警告)
}

/// 临时宏文件(测试完删除)。
fn temp_json(name: &str, content: &str) -> std::path::PathBuf {
    let path =
        std::env::temp_dir().join(format!("lfd-macro-cli-{name}-{}.json", std::process::id()));
    std::fs::write(&path, content).expect("写临时宏文件");
    path
}

/// 工单 02 模块文档的示例宏:M1 按住执行,0ms 按 A、100ms 松 A。
const SAMPLE_JSON: &str = r#"{
    "version": 1,
    "key": "M1",
    "enable": "press",
    "actions": [
        {"t_ms": 0,   "key": "A", "event": "press"},
        {"t_ms": 100, "key": "A", "event": "release"}
    ]
}"#;

#[test]
fn write_arg_parsing_rejects_bad_input() {
    let cases: Vec<&[&str]> = vec![
        &["write"],                          // 缺文件
        &["write", "a.json", "--slot", "9"], // 槽越界
        &["write", "a.json", "--wat"],       // 未知选项
        &["bogus"],                          // 开头不是 write
    ];
    for args in cases {
        let owned: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        assert!(parse_macro_write_args(&owned).is_err(), "必须拒绝:{args:?}");
    }

    let ok = parse_macro_write_args(&[
        "write".to_string(),
        "combo.json".to_string(),
        "--slot".to_string(),
        "3".to_string(),
        "--yes".to_string(),
    ])
    .expect("合法参数应解析");
    assert_eq!(ok.slot, Some(3));
    assert_eq!(ok.path, std::path::PathBuf::from("combo.json"));
    assert!(ok.yes);

    let plain = parse_macro_write_args(&["write".into(), "m.json".into()]).unwrap();
    assert_eq!(plain.slot, None, "槽缺省在装载时取 0");
    assert!(!plain.yes);
}

#[test]
fn load_rejects_bad_macro_files_before_any_frame() {
    // 文件不存在
    let missing = std::env::temp_dir().join("lfd-macro-cli-不存在.json");
    let err = load_macro_file(
        &parse_macro_write_args(&["write".into(), missing.to_str().unwrap().into()]).unwrap(),
    )
    .expect_err("缺文件必须拒绝");
    assert!(err.contains("无法读取"), "{err}");

    // 坏 JSON
    let path = temp_json("bad-json", "{ not json");
    let err = load_macro_file(
        &parse_macro_write_args(&["write".into(), path.to_str().unwrap().into()]).unwrap(),
    )
    .expect_err("坏 JSON 必须拒绝");
    assert!(err.contains("不是可导入的宏文件"), "{err}");
    assert!(err.contains("JSON"), "{err}");
    let _ = std::fs::remove_file(&path);

    // 未知键名
    let path = temp_json(
        "bad-key",
        r#"{"version":1,"key":"Q","enable":"once","actions":[{"t_ms":0,"key":"A","event":"press"}]}"#,
    );
    let err = load_macro_file(
        &parse_macro_write_args(&["write".into(), path.to_str().unwrap().into()]).unwrap(),
    )
    .expect_err("未知键名必须拒绝");
    assert!(err.contains("键名"), "{err}");
    let _ = std::fs::remove_file(&path);

    // 时间点不是 10ms 整倍数
    let path = temp_json(
        "bad-time",
        r#"{"version":1,"key":"M1","enable":"once","actions":[{"t_ms":15,"key":"A","event":"press"}]}"#,
    );
    let err = load_macro_file(
        &parse_macro_write_args(&["write".into(), path.to_str().unwrap().into()]).unwrap(),
    )
    .expect_err("非 10ms 拍必须拒绝");
    assert!(err.contains("t_ms"), "{err}");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn load_assembles_request_from_good_file() {
    let path = temp_json("good", SAMPLE_JSON);
    let req = load_macro_file(
        &parse_macro_write_args(&[
            "write".to_string(),
            path.to_str().unwrap().to_string(),
            "--yes".to_string(),
        ])
        .unwrap(),
    )
    .expect("合法宏文件应装载");
    assert_eq!(req.slot, 0, "槽缺省 0");
    assert!(req.yes);
    assert_eq!(
        req.macro_.key,
        lfd_station_protocol::keymap::KeyId::from_index(18).unwrap()
    );
    assert_eq!(req.macro_.actions.len(), 2);
    assert_eq!(req.macro_.actions[1].t_ms, 100);
    let _ = std::fs::remove_file(&path);
}

/// 从 SAMPLE_JSON 装配的 write 请求(文件路径无关的直构形态)。
fn sample_request(yes: bool) -> MacroWriteRequest {
    MacroWriteRequest {
        macro_: Macro::from_json_str(SAMPLE_JSON).expect("样例 JSON 必须合法"),
        slot: 0,
        yes,
    }
}

/// 手工布 5 个宏(各 1 步、键互不相同)的满表 blob。
fn five_macro_blob() -> Vec<u8> {
    let mut blob = empty_macro_blob();
    blob[MACRO_REGION_OFFSET] = 5; // count = 5(上限)
    blob[MACRO_REGION_OFFSET + 1..MACRO_REGION_OFFSET + 6].copy_from_slice(&[0, 2, 4, 6, 8]);
    for (i, key) in [4u8, 5, 7, 8, 10].iter().enumerate() {
        let base = macro_base(i * 2); // 每宏 2 槽位 = 8 字节
        blob[base] = *key;
        blob[base + 1..base + 3].copy_from_slice(&1u16.to_le_bytes()); // 1 步
        blob[base + 3] = 1; // once
        blob[base + 4..base + 6].copy_from_slice(&0u16.to_le_bytes()); // t = 0
        blob[base + 6] = *key;
        blob[base + 7] = 1; // 按下
    }
    blob
}

#[test]
fn write_without_yes_only_shows_diff_and_keymap_reminder() {
    let mut fake = FakeTransport::new();
    fake.react(235, parcel_frames(&empty_macro_blob(), 235, 0));
    fake.react(229, parcel_frames(&vec![0x11u8; 500], 229, 0));

    let out = run_macro_write(&mut fake, &sample_request(false)).expect("无 --yes 是展示不是错误");

    assert!(out.contains("差异"), "要展示 diff:\n{out}");
    assert!(out.contains("--yes"), "要指明加 --yes 才写:\n{out}");
    // 两层提醒:宏区与键表独立,M1 的 target 不是宏时要提示 keymap set
    assert!(out.contains("键表提醒"), "提醒要在:\n{out}");
    assert!(
        out.contains("keymap set M1 macro"),
        "要给出具体命令:\n{out}"
    );
    let cmds: Vec<u8> = fake.sent().iter().map(|f| f[1]).collect();
    assert!(
        cmds.iter().all(|&c| c == 0xeb || c == 0xe5),
        "不得发出任何写帧,实际 {cmds:?}"
    );
}

#[test]
fn write_with_yes_writes_only_the_macro_region() {
    let mut fake = FakeTransport::new();
    fake.react(235, parcel_frames(&empty_macro_blob(), 235, 0));
    fake.react(229, parcel_frames(&vec![0x11u8; 500], 229, 0));
    fake.react(234, write_acks(234, 79));
    fake.react(231, write_acks(231, 50));

    let out = run_macro_write(&mut fake, &sample_request(true)).expect("--yes 应完成写入");

    assert!(out.contains("断电"), "断电丢失文案必须在:\n{out}");
    assert!(out.contains("原样回写"), "LED 原样回写要说清:\n{out}");

    // 从写帧重组 config blob,断言只有宏区 230..768 变化
    let mut written = vec![0u8; 790];
    let mut seen_start = false;
    for f in fake.sent() {
        match f[1] {
            0xea => seen_start = true,
            0x22 => {
                let idx = f[13] as usize;
                written[idx * 10..idx * 10 + 10].copy_from_slice(&f[2..12]);
            }
            _ => {}
        }
    }
    assert!(seen_start, "config start 帧必须发出");
    let orig = empty_macro_blob();
    let changed: Vec<usize> = (0..790).filter(|&i| written[i] != orig[i]).collect();
    assert!(
        changed
            .iter()
            .all(|&i| (MACRO_REGION_OFFSET..MACRO_REGION_OFFSET + 538).contains(&i)),
        "只允许宏区 538 字节变化,实际变化范围 {:?}",
        (changed.first().copied(), changed.last().copied())
    );
    // 头部与宏体按布局文档手工核对:count=1、偏移 [0]、M1/2 步/press、
    // 0ms 按 A、100ms(10 拍)松 A
    assert_eq!(written[230], 1, "count");
    assert_eq!(written[231], 0, "宏 0 偏移");
    let base = macro_base(0);
    assert_eq!(
        &written[base..base + 12],
        &[
            18, 0x02, 0x00, 0x02, 0x00, 0x00, 0x04, 0x01, 0x0a, 0x00, 0x04, 0x00
        ],
        "宏体(key/actionCount LE/enable + 2 步动作)"
    );
}

#[test]
fn write_sixth_macro_is_rejected_before_any_write_frame() {
    let mut fake = FakeTransport::new();
    fake.react(235, parcel_frames(&five_macro_blob(), 235, 0));
    fake.react(229, parcel_frames(&vec![0x11u8; 500], 229, 0));

    // 绑定到第 6 个键(Z)→ upsert 追加 → 超过 5 宏上限
    let mut req = sample_request(true);
    req.macro_ = Macro::from_json_str(
        r#"{"version":1,"key":"Z","enable":"once","actions":[{"t_ms":0,"key":"A","event":"press"}]}"#,
    )
    .unwrap();

    let err = run_macro_write(&mut fake, &req).expect_err("满表追加必须拒绝");
    assert!(err.to_string().contains("上限"), "错误要说明上限:{err}");
    let cmds: Vec<u8> = fake.sent().iter().map(|f| f[1]).collect();
    assert!(
        cmds.iter().all(|&c| c == 0xeb || c == 0xe5),
        "拒绝路径不得发写帧,实际 {cmds:?}"
    );
}

#[test]
fn write_identical_macro_is_a_noop() {
    let mut fake = FakeTransport::new();
    // 设备上已有同一个 M1 宏(one_macro_blob 的偏移表按 encode 形态置 0)
    let mut blob = one_macro_blob();
    blob[MACRO_REGION_OFFSET + 1..MACRO_REGION_OFFSET + 6].fill(0);
    fake.react(235, parcel_frames(&blob, 235, 0));
    fake.react(229, parcel_frames(&vec![0x11u8; 500], 229, 0));

    let out = run_macro_write(&mut fake, &sample_request(true)).expect("no-op 不是错误");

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

/// `macro --help`:show/write 用法与危险分级文案(照 config_usage 先例把
/// 帮助钉成契约——JSON 形态要素、上限、upsert 语义、两层独立的键表
/// 提醒、config 写 = 需确认、断电丢失、flash 保存二次确认)。
#[test]
fn usage_documents_show_write_and_danger_levels() {
    let usage = macro_usage();
    for expected in [
        "macro show",
        "macro write",
        "JSON",
        "10ms",
        "enable",
        "none",
        "once",
        "press",
        "click",
        "upsert",
        "键表",
        "keymap set",
        "--yes",
        "diff",
        "危险分级",
        "断电",
        "二次确认",
    ] {
        assert!(usage.contains(expected), "帮助缺少 {expected:?}:\n{usage}");
    }
}

#[test]
fn write_reminder_confirms_when_keymap_target_is_already_macro() {
    let mut fake = FakeTransport::new();
    let mut blob = empty_macro_blob();
    blob[13 + 18 * 3] = 0x20; // M1 键表行 target = 宏
    fake.react(235, parcel_frames(&blob, 235, 0));
    fake.react(229, parcel_frames(&vec![0x11u8; 500], 229, 0));

    let out = run_macro_write(&mut fake, &sample_request(false)).expect("应成功展示");
    assert!(
        out.contains("target 已是宏") && out.contains("无需再改键表"),
        "target 已是宏时提醒要说清:\n{out}"
    );
}
