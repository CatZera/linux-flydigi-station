//! `config title/use/list` CLI 接缝测试(M4-5 工单 02):FakeTransport
//! 脚本化读(EB parcel 流)与 flash 族 payload 回显,断言渲染文本、写帧
//! 字节与读序纪律(照 keymap_cli/macro_cli 先例)。

mod common;

use lfd_stationctl::profile::{
    TitleSetRequest, parse_title_set_args, parse_use_args, run_title_get, run_title_set, run_use,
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

/// 带 v3.0 头(00 03 → 79 包)与指定标题字节(770..789,UTF-16LE)
/// 的 config blob——标题字节按布局文档手工布,与实现独立。
fn blob_with_title(title_utf16le: &[u8]) -> Vec<u8> {
    let mut blob = vec![0u8; 790];
    blob[1] = 0x03;
    blob[770..770 + title_utf16le.len()].copy_from_slice(title_utf16le);
    blob
}

/// 出厂槽 0 标题"常规":常=U+5E38、规=U+89C4,UTF-16LE 即 38 5E C4 89。
#[test]
fn title_get_renders_the_slots_title() {
    let mut fake = FakeTransport::new();
    fake.react(
        235,
        parcel_frames(&blob_with_title(&[0x38, 0x5e, 0xc4, 0x89]), 235, 0),
    );

    let out = run_title_get(&mut fake, 0).expect("读标题应成功");

    assert!(out.contains("常规"), "要渲染标题:\n{out}");
    assert!(out.contains("槽 0"), "要说明槽号:\n{out}");
    // 只发一条读当前槽 blob 的短命令:05 EB 00 零填充至 12 字节
    assert_eq!(
        fake.sent(),
        [vec![0x05, 0xeb, 0x00, 0, 0, 0, 0, 0, 0, 0, 0, 0]]
    );
}

/// 槽 1 现状:标题"枪战"(枪=U+67AA、战=U+6218)。
fn titled_blob(title_utf16le: &[u8]) -> Vec<u8> {
    blob_with_title(title_utf16le)
}

fn current_led() -> Vec<u8> {
    vec![0x11u8; 500]
}

fn script_slot_read(fake: &mut FakeTransport, config: &[u8]) {
    fake.react(235, parcel_frames(config, 235, 0));
    fake.react(229, parcel_frames(&current_led(), 229, 0));
}

#[test]
fn title_set_without_yes_only_shows_diff() {
    let mut fake = FakeTransport::new();
    script_slot_read(&mut fake, &titled_blob(&[0x67, 0xaa, 0x18, 0x62])); // 枪战

    let out = run_title_set(
        &mut fake,
        &TitleSetRequest {
            slot: 1,
            title: "FPS".to_string(),
            yes: false,
        },
    )
    .expect("无 --yes 是展示不是错误");

    assert!(out.contains("FPS"), "要说明目标标题:\n{out}");
    assert!(out.contains("槽 1"), "要说明槽号:\n{out}");
    assert!(out.contains("差异"), "要展示 diff:\n{out}");
    assert!(out.contains("--yes"), "要指明加 --yes 才写:\n{out}");
    let cmds: Vec<u8> = fake.sent().iter().map(|f| f[1]).collect();
    assert!(
        cmds.iter().all(|&c| c == 0xeb || c == 0xe5),
        "不得发出任何写帧,实际 {cmds:?}"
    );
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
fn title_set_with_yes_rewrites_only_the_20_title_bytes() {
    let mut fake = FakeTransport::new();
    let original = titled_blob(&[0x67, 0xaa, 0x18, 0x62]); // 枪战
    script_slot_read(&mut fake, &original);
    fake.react(234, common::write_acks(234, 79));
    fake.react(231, common::write_acks(231, 50));

    let out = run_title_set(
        &mut fake,
        &TitleSetRequest {
            slot: 1,
            title: "FPS".to_string(),
            yes: true,
        },
    )
    .expect("--yes 应完成写入");

    assert!(out.contains("断电"), "断电丢失文案必须在:\n{out}");

    let written = reassemble_written(fake.sent());
    assert!(
        fake.sent().iter().any(|f| f[1] == 0xea),
        "config start 帧必须发出"
    );
    let changed: Vec<usize> = (0..790).filter(|&i| written[i] != original[i]).collect();
    assert!(
        changed.iter().all(|&i| (770..790).contains(&i)),
        "只允许标题区 20 字节变化,实际 {changed:?}"
    );
    // FPS = 46 00 50 00 53 00 + 零填充
    assert_eq!(
        &written[770..776],
        &[0x46, 0x00, 0x50, 0x00, 0x53, 0x00],
        "标题区应为 \"FPS\" 的 UTF-16LE"
    );
    // LED 原样回写:50 个 05 33 数据帧全在
    let led_data_frames = fake.sent().iter().filter(|f| f[1] == 0x33).count();
    assert_eq!(led_data_frames, 50, "LED blob 原样回写 50 包");
}

#[test]
fn title_set_to_the_current_title_is_a_noop() {
    let mut fake = FakeTransport::new();
    let same = titled_blob(&[0x46, 0x00, 0x50, 0x00, 0x53, 0x00]); // FPS
    script_slot_read(&mut fake, &same);

    let out = run_title_set(
        &mut fake,
        &TitleSetRequest {
            slot: 1,
            title: "FPS".to_string(),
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
fn title_set_args_are_validated_before_any_device_io() {
    let owned = |args: &[&str]| -> Vec<String> { args.iter().map(|s| s.to_string()).collect() };

    // 拒绝:开头不是 set、缺槽/缺名、槽越界、11 码元 ASCII、6 个 emoji
    // (增补平面每字符 2 码元 = 12)、未知选项
    for args in [
        vec!["get", "0"],
        vec!["set"],
        vec!["set", "0"],
        vec!["set", "9", "FPS"],
        vec!["set", "0", "abcdefghijk"],
        vec!["set", "0", "🎮🎮🎮🎮🎮🎮"],
        vec!["set", "0", "FPS", "--wat"],
        vec!["set", "0", "FPS", "extra"],
    ] {
        let err = parse_title_set_args(&owned(&args)).expect_err(&format!("必须拒绝:{args:?}"));
        assert!(!err.is_empty());
    }

    // 合法:10 码元 ASCII、5 个 emoji(=10 码元)、中文、--yes 就位
    let ok =
        parse_title_set_args(&owned(&["set", "3", "0123456789", "--yes"])).expect("10 码元应解析");
    assert_eq!(
        ok,
        TitleSetRequest {
            slot: 3,
            title: "0123456789".to_string(),
            yes: true,
        }
    );
    let emoji = parse_title_set_args(&owned(&["set", "0", "🎮🎮🎮🎮🎮"]))
        .expect("5 个 emoji = 10 码元,应解析");
    assert_eq!(emoji.slot, 0);
    let zh = parse_title_set_args(&owned(&["set", "7", "赛车游戏档"])).expect("中文应解析");
    assert_eq!(zh.title, "赛车游戏档");
    assert!(!zh.yes);
}

/// `05 50 05`(切换激活槽)的 ack:flash 族 payload 回显 `[50, 05]`
/// 在 r[3..](按 50 02 实测形态类推)。
fn switch_ack() -> Vec<u8> {
    let mut reply = [0u8; 32];
    reply[0] = 0x04;
    reply[3] = 0x50;
    reply[4] = 0x05;
    reply.to_vec()
}

#[test]
fn use_switches_the_active_slot_with_the_documented_frame() {
    let mut fake = FakeTransport::new();
    fake.push_reply(switch_ack());

    let out = run_use(&mut fake, 1).expect("切换应成功");

    // 帧字节:05 50 05 01,零填充至 12 字节
    assert_eq!(
        fake.sent(),
        [vec![0x05, 0x50, 0x05, 0x01, 0, 0, 0, 0, 0, 0, 0, 0]]
    );
    assert!(out.contains("槽 1"), "要说明目标槽:\n{out}");
    assert!(out.contains("立即"), "灯效/映射立即跟随:\n{out}");
    assert!(out.contains("不涉及 blob 写"), "断电语义要说清:\n{out}");
    // 保守文案:该槽若有未保存修改,以 flash 内容为准
    assert!(out.contains("flash"), "保守文案在场:\n{out}");
}

#[test]
fn use_rejects_out_of_range_slots_before_any_frame() {
    let mut fake = FakeTransport::new();
    let err = run_use(&mut fake, 8).expect_err("槽 8 必须拒绝");
    assert!(fake.sent().is_empty(), "不得发任何帧");
    assert!(err.to_string().contains("8"), "错误要带上槽号:{}", err);

    let owned = |args: &[&str]| -> Vec<String> { args.iter().map(|s| s.to_string()).collect() };
    assert!(parse_use_args(&owned(&["8"])).is_err());
    assert!(parse_use_args(&owned(&[])).is_err());
    assert!(parse_use_args(&owned(&["1", "2"])).is_err());
    assert!(parse_use_args(&owned(&["--wat"])).is_err());
    assert_eq!(parse_use_args(&owned(&["7"])).unwrap(), 7);
}

/// FakeTransport 的 react 脚本化语义对 payload-echo 事务同样成立:
/// 命令(如 05 50 05,cmd 字节 0x50)发出时其应答才入队——"设备的
/// 应答跟着命令走",不分等待路径(transact / transact_payload_echo)。
/// 这是 config list 的"枚举后重发 05 50 05"ack 脚本化的前提:前面的
/// blob 读收尾会 drain 掉预推的应答,只有 react 的按命令触发能活下来。
#[test]
fn fake_transport_reactions_fire_for_payload_echo_transactions() {
    use lfd_stationctl::transport::CommandTransport;

    let mut fake = FakeTransport::new();
    fake.react(0x50, [switch_ack()]);

    let reply = fake
        .transact_payload_echo(
            &[0x05, 0x50, 0x05, 0x02, 0, 0, 0, 0, 0, 0, 0, 0],
            &[0x50, 0x05],
        )
        .expect("react 预设的 ack 应被 payload-echo 事务取到");
    assert_eq!(reply, switch_ack());
}
