//! `config title/use/list` CLI 接缝测试(M4-5 工单 02):FakeTransport
//! 脚本化读(EB parcel 流)与 flash 族 payload 回显,断言渲染文本、写帧
//! 字节与读序纪律(照 keymap_cli/macro_cli 先例)。

mod common;

use lfd_stationctl::profile::{
    TitleSetRequest, parse_title_set_args, run_title_get, run_title_set,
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
