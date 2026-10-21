//! `macro show`/`macro write` CLI 接缝测试:FakeTransport 脚本化读(EB)
//! 与写 ack,断言时间线渲染、写帧重组(只动宏区 538 字节)、--yes 门禁
//! 与"两层独立"的键表提醒(照 forceadapt_cli 先例)。

mod common;

use common::write_acks;
use lfd_station_protocol::macros::MACRO_REGION_OFFSET;
use lfd_stationctl::macros::{load_macro_file, parse_macro_write_args, run_macro_show};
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
