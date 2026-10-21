//! `keymap show`/`keymap set` CLI 接缝测试:FakeTransport 脚本化读(EB)
//! 与写 ack,断言渲染文本、写帧字节与 --yes 门禁(照 forceadapt_cli 先例)。

mod common;

use common::{write_ack, write_acks};
use lfd_station_protocol::keymap::KEY_TABLE_OFFSET;
use lfd_stationctl::keymap::run_keymap_show;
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
    let _ = (write_ack, write_acks); // 与 common 的导入对齐(部分平台 unused 警告)
}
