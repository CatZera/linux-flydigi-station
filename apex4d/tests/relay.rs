//! 中继管线接缝测试(spec Testing Decisions #2):
//! 注入合成 vendor 报文 → 断言发出的虚拟 DS 输入报文与 feature 应答。

mod common;

use apex4_protocol::dualsense::report_descriptor;
use apex4d::relay::Relay;
use common::FakeUhidBackend;

/// 合成一帧 vendor 输入(与 protocol 侧金样本同一布局)。
fn vendor_frame() -> [u8; 32] {
    let mut f = [0u8; 32];
    f[0] = 0x04;
    f[7] = 0x0C; // M1 + M4(工单 05 之前不映射,仅解码)
    f[8] = 0x08; // Home
    f[9] = 0x11; // Up + A
    f[10] = 0xA5; // Y + LB + R2(数字) + R3
    f[15] = 0x20;
    f[16] = 0x03;
    f[17] = 0x40; // 右摇杆 X = 64
    f[18] = 0x34;
    f[19] = 0xC0; // 右摇杆 Y = 192
    f[20] = 0xF1;
    f[21] = 0x7F; // 左摇杆 X = 127(中心)
    f[22] = 0x60; // 左摇杆 Y = 96
    f[23] = 0x7F; // L2 = 127
    f[24] = 0x00; // R2 = 0
    f
}

#[test]
fn creates_a_dualsense_edge_with_the_real_descriptor() {
    let backend = FakeUhidBackend::default();
    let relay = Relay::new(&backend).expect("假后端创建应成功");
    drop(relay);

    let records = backend.records.lock().unwrap();
    let creates = &records.creates;
    assert_eq!(creates.len(), 1, "Relay 启动即创建虚拟设备");
    let params = &creates[0];
    // hid-playstation 只凭 product id 0x0DF2 认 Edge;
    // 描述符沿用普通 DualSense 的 289 字节真机描述符
    assert_eq!(params.product, 0x0DF2);
    assert_eq!(params.vendor, 0x054C);
    assert_eq!(params.report_descriptor, report_descriptor());
    assert!(
        params.name.contains("DualSense Edge"),
        "名字自述身份:{}",
        params.name
    );
}
