//! `forceadapt show/set` CLI 接缝测试:FakeTransport 脚本化读(EB/E5)
//! 与写 ack(文档族),断言渲染文本、写帧字节与 --yes 门禁。

mod common;

use common::{write_ack, write_acks};
use lfd_station_protocol::forceadapt::{
    ADAPTER_L_OFFSET, ADAPTER_R_OFFSET, AdapterMode, Side, TriggerAdapter,
};
use lfd_stationctl::forceadapt::{
    ForceAdaptRequest, parse_forceadapt_args, run_forceadapt, run_forceadapt_show,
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

/// 设备当前状态:全零 blob(v3.0 头)+ 左=Normal 预设、右=Lock(80)。
fn current_blob() -> Vec<u8> {
    let mut blob = vec![0u8; 790];
    blob[0] = 0x00;
    blob[1] = 0x03; // protoVersion v3.0
    TriggerAdapter::menu_preset(AdapterMode::Normal).write_into(&mut blob, Side::Left);
    // 手写 Lock(80) 块:与 to_block 等价,避免测试自证
    blob[ADAPTER_R_OFFSET] = 4;
    blob[ADAPTER_R_OFFSET + 10..ADAPTER_R_OFFSET + 15].copy_from_slice(&[80, 250, 1, 0, 0]);
    blob
}

fn current_led() -> Vec<u8> {
    vec![0x11u8; 500]
}

fn script_read(fake: &mut FakeTransport) {
    fake.react(235, parcel_frames(&current_blob(), 235, 0));
    fake.react(229, parcel_frames(&current_led(), 229, 0));
}

#[test]
fn show_renders_both_sides_with_mode_and_params() {
    let mut fake = FakeTransport::new();
    script_read(&mut fake);

    let out = run_forceadapt_show(&mut fake, 0).expect("show 应成功");
    assert!(out.contains("左扳机"), "要点名侧:\n{out}");
    assert!(out.contains("右扳机"), "要点名侧:\n{out}");
    assert!(out.contains("常规"), "左=Normal 预设:\n{out}");
    assert!(out.contains("扳机锁"), "右=Lock:\n{out}");
    assert!(out.contains("80"), "锁位置 80 要显示:\n{out}");
}

#[test]
fn show_flags_unknown_mode_without_panicking() {
    let mut blob = current_blob();
    blob[ADAPTER_L_OFFSET] = 9; // 未知 type
    let mut fake = FakeTransport::new();
    fake.react(235, parcel_frames(&blob, 235, 0));

    let out = run_forceadapt_show(&mut fake, 0).expect("未知块也要能 show");
    assert!(
        out.contains("未知") || out.contains("0x09"),
        "要标注未知模式:\n{out}"
    );
}

#[test]
fn set_without_yes_only_shows_diff() {
    let mut fake = FakeTransport::new();
    script_read(&mut fake);

    let out = run_forceadapt(
        &mut fake,
        &ForceAdaptRequest {
            slot: 0,
            side: Side::Right,
            config: lfd_station_protocol::forceadapt::AdapterConfig::Lock { pos: 120 },
            yes: false,
        },
    )
    .expect("无 --yes 是展示不是错误");

    assert!(
        out.contains("差异") || out.contains("diff"),
        "要展示 diff:\n{out}"
    );
    assert!(out.contains("--yes"), "要指明加 --yes 才写:\n{out}");
    // 只读了 diff 所需的 config+LED,一帧写都没发
    let cmds: Vec<u8> = fake.sent().iter().map(|f| f[1]).collect();
    assert!(
        cmds.iter().all(|&c| c == 0xeb || c == 0xe5),
        "不得发出任何写帧,实际 {cmds:?}"
    );
}

#[test]
fn set_with_yes_writes_only_the_adapter_twenty_bytes() {
    let mut fake = FakeTransport::new();
    script_read(&mut fake);
    fake.react(234, write_acks(234, 79));
    fake.react(231, write_acks(231, 50));

    let out = run_forceadapt(
        &mut fake,
        &ForceAdaptRequest {
            slot: 0,
            side: Side::Right,
            config: lfd_station_protocol::forceadapt::AdapterConfig::Lock { pos: 120 },
            yes: true,
        },
    )
    .expect("--yes 应完成写入");

    assert!(out.contains("120"), "输出要体现新参数:\n{out}");
    assert!(out.contains("断电"), "断电丢失文案必须在:\n{out}");

    // 从写帧重组 config blob,断言只有右扳机 20 字节变化
    let mut written = vec![0u8; 790];
    let mut seen_start = false;
    for f in fake.sent() {
        match f[1] {
            0xea => seen_start = true, // config 写 start
            0x22 => {
                // config 数据帧:05 22 <10B> A0 <idx>
                let idx = f[13] as usize;
                written[idx * 10..idx * 10 + 10].copy_from_slice(&f[2..12]);
            }
            _ => {}
        }
    }
    assert!(seen_start, "config start 帧必须发出");
    let orig = current_blob();
    let changed: Vec<usize> = (0..790).filter(|&i| written[i] != orig[i]).collect();
    assert!(
        changed
            .iter()
            .all(|&i| (ADAPTER_R_OFFSET..ADAPTER_R_OFFSET + 20).contains(&i)),
        "只允许右侧块变化,实际 {changed:?}"
    );
    assert_eq!(
        &written[ADAPTER_R_OFFSET + 10..ADAPTER_R_OFFSET + 13],
        &[120, 250, 1]
    );
}

#[test]
fn set_to_current_state_is_a_noop() {
    let mut fake = FakeTransport::new();
    script_read(&mut fake);

    let out = run_forceadapt(
        &mut fake,
        &ForceAdaptRequest {
            slot: 0,
            side: Side::Left,
            // 左已是 Normal 预设;再 set Normal → 除 dataVersion 外无差异
            config: lfd_station_protocol::forceadapt::AdapterConfig::Normal,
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
        &["set", "X", "lock", "--pos", "80"],    // 侧拼错
        &["set", "L", "turbo"],                  // 模式名不存在
        &["set", "L", "lock"],                   // 缺 --pos
        &["set", "L", "lock", "--pos", "10"],    // pos 越界(20–200)
        &["set", "L", "racing", "--start", "0"], // 缺 --damping
        &["set", "L", "racing", "--start", "0", "--damping", "0"], // damping 越界
        &["show", "--slot", "9"],                // 槽越界
    ];
    for args in cases {
        let owned: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        let err = parse_forceadapt_args(&owned).expect_err(&format!("必须拒绝:{args:?}"));
        assert!(!err.is_empty());
    }
    // 合法解析:参数齐全、--yes/--slot 就位
    let ok = parse_forceadapt_args(&[
        "set".to_string(),
        "R".to_string(),
        "recoil".to_string(),
        "--start".to_string(),
        "10".to_string(),
        "--force".to_string(),
        "1".to_string(),
        "--strength".to_string(),
        "50".to_string(),
        "--freq".to_string(),
        "15".to_string(),
        "--out".to_string(),
        "--slot".to_string(),
        "2".to_string(),
        "--yes".to_string(),
    ])
    .expect("合法参数应解析");
    match ok {
        ForceAdaptRequest {
            slot: 2,
            side: Side::Right,
            yes: true,
            ..
        } => {}
        other => panic!("解析结果不对:{other:?}"),
    }
    let _ = write_ack; // 与 common 的导入对齐(部分平台 unused 警告)
}
