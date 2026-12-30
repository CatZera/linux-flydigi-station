//! `config title/use/list` CLI 接缝测试(M4-5 工单 02):FakeTransport
//! 脚本化读(EB parcel 流)与 flash 族 payload 回显,断言渲染文本、写帧
//! 字节与读序纪律(照 keymap_cli/macro_cli 先例)。

mod common;

use lfd_stationctl::profile::{
    TitleSetRequest, parse_title_set_args, parse_use_args, run_list, run_title_get, run_title_set,
    run_use,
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
    fake.react(0xeb, parcel_frames(&blob_with_title(&[]), 0xeb, 0));

    let out = run_use(&mut fake, 1).expect("切换应成功(fire-and-forget,不等 [50, 05] ack)");

    // 先读一次槽 1 定位游标,再发 05 50 05 01(零填充至 12 字节)
    assert_eq!(
        fake.sent(),
        [
            vec![0x05, 0xeb, 0x01, 0, 0, 0, 0, 0, 0, 0, 0, 0],
            vec![0x05, 0x50, 0x05, 0x01, 0, 0, 0, 0, 0, 0, 0, 0],
        ]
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

/// `05 EB A0`(当前槽查询)的实机抓包应答形态:
/// `04 ff f0 aa ac <slot> a0 04 ...`, `r[15]=0x00`。
fn active_slot_reply(slot: u8) -> Vec<u8> {
    let mut reply = [0u8; 32];
    reply[0] = 0x04;
    reply[1] = 0xff;
    reply[2] = 0xf0;
    reply[3] = 0xaa;
    reply[4] = 0xac;
    reply[5] = slot;
    reply[6] = 0xa0;
    reply[7] = 0x04;
    reply[15] = 0x00;
    reply.to_vec()
}

/// 8 槽标题:0–3 = 出厂手柄档名(常规/枪战/格斗/赛车,UTF-16LE 手工
/// 布字节),4–7 = 空。
fn eight_slot_blobs() -> Vec<Vec<u8>> {
    let titles: [&[u8]; 8] = [
        &[0x38, 0x5e, 0xc4, 0x89], // 常规
        &[0xaa, 0x67, 0x18, 0x62], // 枪战
        &[0x3c, 0x68, 0x97, 0x65], // 格斗
        &[0x5b, 0x8d, 0x66, 0x8f], // 赛车
        &[],
        &[],
        &[],
        &[],
    ];
    titles.iter().map(|t| blob_with_title(t)).collect()
}

#[test]
fn list_queries_active_first_reads_all_slots_then_reapplies() {
    let mut fake = FakeTransport::new();
    let blobs = eight_slot_blobs();
    // 每条 235 命令一条应答流(设备的应答跟着命令走):查询最先,
    // 随后 8 槽的 parcel 流按 0..=7 依次供流,最后恢复槽 2 再读一次定位游标
    fake.react(235, [active_slot_reply(2)]);
    for blob in &blobs {
        fake.react(235, parcel_frames(blob, 235, 0));
    }
    fake.react(235, parcel_frames(&blobs[2], 235, 0));

    let out = run_list(&mut fake).expect("list 应成功");

    // 读序纪律 1:查询帧(05 EB A0)必须最先发——游标语义决定了它只在
    // 一连串槽读之前可信
    assert_eq!(
        fake.sent().first(),
        Some(&vec![0x05, 0xeb, 0xa0, 0, 0, 0, 0, 0, 0, 0, 0, 0])
    );
    // 读序纪律 2:逐槽 config 读按 0..=7 顺序,末尾再读槽 2 定位游标;只读 config 不读 LED
    let slot_reads: Vec<u8> = fake
        .sent()
        .iter()
        .filter(|f| f[1] == 0xeb)
        .skip(1)
        .map(|f| f[2])
        .collect();
    let mut expected_reads = (0..=7u8).collect::<Vec<_>>();
    expected_reads.push(2);
    assert_eq!(slot_reads, expected_reads);
    assert!(
        fake.sent().iter().all(|f| f[1] != 0xe5),
        "list 不读 LED(T11 读序纪律)"
    );
    // 读序纪律 3:枚举后先 05 EB 02 定位游标,再 fire-and-forget 重发 05 50 05 02
    assert_eq!(
        &fake.sent()[fake.sent().len() - 2..],
        &[
            vec![0x05, 0xeb, 0x02, 0, 0, 0, 0, 0, 0, 0, 0, 0],
            vec![0x05, 0x50, 0x05, 0x02, 0, 0, 0, 0, 0, 0, 0, 0],
        ]
    );
    assert!(
        fake.sent().iter().all(|f| f[1] != 0xea && f[1] != 0xe7),
        "list 是纯读,不得发任何写帧"
    );

    // 渲染:8 槽全列、四个标题在场、激活标记恰在槽 2 行
    for slot in 0..=7u8 {
        assert!(
            out.contains(&format!("槽 {slot}")),
            "槽 {slot} 要列出:\n{out}"
        );
    }
    for name in ["常规", "枪战", "格斗", "赛车"] {
        assert!(out.contains(name), "标题 {name} 要在场:\n{out}");
    }
    let active_line = out.lines().find(|l| l.contains("槽 2")).expect("槽 2 行");
    assert!(active_line.contains("格斗"), "槽 2 标题要在:\n{out}");
    assert!(active_line.contains("激活"), "激活标记要在槽 2 行:\n{out}");
    let other = out.lines().find(|l| l.contains("槽 5")).expect("槽 5 行");
    assert!(!other.contains("激活"), "非激活槽不得带标记:\n{out}");
    assert!(out.contains("(空)"), "空标题如实标注:\n{out}");
}

#[test]
fn list_degrades_gracefully_when_the_active_query_reply_does_not_parse() {
    let mut fake = FakeTransport::new();
    let blobs = eight_slot_blobs();
    // 查询有应答但不是推定形状(普通输入帧:byte 15 无回显)
    let mut plain = [0u8; 32];
    plain[0] = 0x04;
    fake.react(235, [plain.to_vec()]);
    for blob in &blobs {
        fake.react(235, parcel_frames(blob, 235, 0));
    }

    let out = run_list(&mut fake).expect("形状不符是降级不是错误");

    // 8 槽仍然全列,但没有任何激活标记
    for slot in 0..=7u8 {
        assert!(
            out.contains(&format!("槽 {slot}")),
            "槽 {slot} 要列出:\n{out}"
        );
    }
    assert!(
        !out.lines().any(|l| l.contains("←")),
        "形状不符时不得标激活标记:\n{out}"
    );
    // 如实说明:未知 + 实测形状 + 切回指引;且不得发任何重发帧(不知道
    // 该恢复谁)
    assert!(out.contains("未知"), "要说清激活槽未知:\n{out}");
    assert!(out.contains("r[3]=AA r[4]=AC r[5]=槽"), "要说明实测应答形态:\n{out}");
    assert!(
        fake.sent().iter().all(|f| f[1] != 0x50),
        "未知激活槽时不得盲发 05 50 05"
    );
}

/// `config --help` 的危险分级契约(照 config_usage/keymap_usage 先例):
/// 三个新子命令的用法、危险级与 caveat 语义都要钉进帮助。
#[test]
fn config_usage_documents_the_profile_subcommands() {
    let usage = lfd_stationctl::config::config_usage();
    for expected in [
        "title get",
        "title set",
        "use <槽>",
        "list",
        "激活",
        "纯读",
        "需确认",
        "UCS-2 码元",
        "立即",
    ] {
        assert!(
            usage.contains(expected),
            "config 帮助缺少 {expected:?}:\n{usage}"
        );
    }
}
