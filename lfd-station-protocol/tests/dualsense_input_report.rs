//! DualSense 输入报文(report id 0x01,64 字节)编码金样本。
//!
//! 期望数组按参考实现 ds5.py `InputState.pack` 的布局手工拼装,
//! 每个落点独立标注;报文布局事实见调研笔记 04 §5。

use lfd_station_protocol::dualsense::{
    DsInputState, EDGE_FN1, HAT_W, L1, L2, OPTIONS, PS_HOME, SQUARE,
};

#[test]
fn packs_every_field_into_the_64_byte_report() {
    let mut st = DsInputState {
        left: (0x80, 0x40),
        right: (0xFF, 0x00),
        l2: 0x7F,
        r2: 0x00,
        hat: HAT_W,
        buttons0: SQUARE,
        buttons1: L1 | L2 | OPTIONS,
        buttons2: PS_HOME | EDGE_FN1,
        seq: 0x2A,
        gyro: [1, -2, 3],
        accel: [-4, 5, -6],
        sensor_timestamp: 0x1122_3344,
    };

    let mut expected = [0u8; 64];
    expected[0] = 0x01; // report id
    expected[1] = 0x80; // 左摇杆 X
    expected[2] = 0x40; // 左摇杆 Y
    expected[3] = 0xFF; // 右摇杆 X
    expected[4] = 0x00; // 右摇杆 Y
    expected[5] = 0x7F; // L2 模拟
    expected[6] = 0x00; // R2 模拟
    expected[7] = 0x2A; // 序号计数器
    expected[8] = 0x16; // 低 nibble hat=6(W),高 nibble square
    expected[9] = 0x25; // L1|L2|Options
    expected[10] = 0x11; // PS|FN1(Edge bits 4–7)
    expected[16] = 0x01; // gyro[0] = 1
    expected[18] = 0xFE;
    expected[19] = 0xFF; // gyro[1] = -2
    expected[20] = 0x03; // gyro[2] = 3
    expected[22] = 0xFC;
    expected[23] = 0xFF; // accel[0] = -4
    expected[24] = 0x05; // accel[1] = 5
    expected[26] = 0xFA;
    expected[27] = 0xFF; // accel[2] = -6
    expected[28] = 0x44; // 传感器时间戳 u32 LE(⅓ µs 单位)
    expected[29] = 0x33;
    expected[30] = 0x22;
    expected[31] = 0x11;
    expected[33] = 0x80; // 触摸点 0 无接触(contact bit7 置位)
    expected[37] = 0x80; // 触摸点 1 无接触
    expected[53] = 0x2A; // 低 nibble 电量 10/10,高 nibble BATTERY_FULL
    expected[54] = 0x0C; // 参考实现固定值

    assert_eq!(st.pack(), expected);

    // 序号每帧 +1
    let next = st.pack();
    assert_eq!(next[7], 0x2B);
}

#[test]
fn neutral_state_packs_centred_with_active_touch_absence() {
    let mut st = DsInputState::neutral();
    let report = st.pack();
    assert_eq!(report[0], 0x01);
    assert_eq!(report[1], 0x80, "左摇杆 X 中心");
    assert_eq!(report[2], 0x80);
    assert_eq!(report[3], 0x80);
    assert_eq!(report[4], 0x80);
    assert_eq!(report[5], 0, "L2 松开");
    assert_eq!(report[8], 0x08, "hat 中性 = 8");
    assert_eq!(report[9], 0);
    assert_eq!(report[10], 0);
    assert_eq!(report[33], 0x80);
    assert_eq!(report[37], 0x80);
    assert_eq!(report[53], 0x2A, "电量恒报满格(参考实现行为)");
    assert_eq!(report[54], 0x0C);
}

#[test]
fn sequence_counter_wraps_at_256() {
    let mut st = DsInputState::neutral();
    st.seq = 0xFF;
    assert_eq!(st.pack()[7], 0xFF);
    assert_eq!(st.pack()[7], 0x00, "序号 u8 回绕");
}
