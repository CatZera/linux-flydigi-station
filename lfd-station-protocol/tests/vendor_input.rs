//! vendor 输入报文(report id 0x04,32 字节)解码接缝测试。
//!
//! 金样本字节按调研笔记 03(来源 PROTOCOL.md 输入报文逐字节表)构造,
//! 期望值逐字段手写,不复用实现。

use lfd_station_protocol::vendor_input::{
    INPUT_REPORT_ID, INPUT_REPORT_LEN, decode_input, is_command_reply,
};

/// 一帧覆盖全部字段的合成 vendor 输入帧。
///
/// 布局(0 起):[7] 背键 bits 3,5,4,2=M1..M4;[8] bit3=Home;
/// [9] b0 Up b4 A b7 X;[10] b0 Y b2 LB b5 R2 b7 R3;
/// [11:17] 加速度计 XYZ int16 LE;[17]/[19] 右摇杆 X/Y;
/// [18]+[20] gyro yaw 不连续 int16;[21]/[22] 左摇杆 X/Y;
/// [23]/[24] L2/R2 模拟量;[26:27] pitch;[29:30] roll。
fn sample_frame() -> [u8; 32] {
    let mut f = [0u8; 32];
    f[0] = 0x04; // report id
    f[1] = 0xFE; // 状态帧标记(macOS 观测:状态帧 04 FE、应答帧 04 FF)
    f[7] = 0x0C; // bit3 + bit2 → M1 与 M4(位序≠物理序的陷阱)
    f[8] = 0x08; // bit3 = Home
    f[9] = 0x11; // b0 Up + b4 A
    f[10] = 0xA5; // b0 Y + b2 LB + b5 R2(数字) + b7 R3
    f[11] = 0x48;
    f[12] = 0x03; // accel X = 0x0348 = 840
    f[13] = 0x9C;
    f[14] = 0xFE; // accel Y = 0xFE9C = -356
    f[15] = 0x20;
    f[16] = 0x03; // accel Z = 0x0320 = 800(byte15=0x20 不是回显值)
    f[17] = 0x40; // 左摇杆 X = 64(2026-10-22 有线实机裁决:17/19=左)
    f[18] = 0x34; // gyro yaw 低半
    f[19] = 0xC0; // 左摇杆 Y = 192
    f[20] = 0xF1; // gyro yaw 高半 → 0xF134 = -3788
    f[21] = 0x7F; // 右摇杆 X = 127(中心)
    f[22] = 0x60; // 右摇杆 Y = 96
    f[23] = 0x7F; // L2 模拟 = 127
    f[24] = 0x00; // R2 模拟 = 0
    f[26] = 0x12;
    f[27] = 0xFC; // gyro pitch = 0xFC12 = -1014
    f[29] = 0xCD;
    f[30] = 0xAB; // gyro roll = 0xABCD = -21555
    f
}

#[test]
fn decodes_every_field_of_a_input_frame() {
    let v = decode_input(&sample_frame()).expect("合法 0x04 帧应解码成功");

    // 按键:byte 9/10 位布局(笔记 03 §3,与 §1 的 L2/R2/L3/R3 位一致)
    assert!(v.dpad_up);
    assert!(!v.dpad_right && !v.dpad_down && !v.dpad_left);
    assert!(v.a && v.y && v.lb && v.r2_pressed && v.r3);
    assert!(!v.b && !v.x && !v.rb && !v.l2_pressed && !v.l3 && !v.select && !v.start);

    // Home:byte 8 bit 3(Consumer page 键,vendor 流才有)
    assert!(v.home);

    // 背键 M1..M4 物理左→右 = bits 3,5,4,2(不是 2,3,4,5)
    assert_eq!(v.paddles, [true, false, false, true]);

    // 摇杆:17/19 = 左、21/22 = 右(2026-10-22 有线实机裁决;0x7f 中心)
    assert_eq!(v.left_stick, (0x40, 0xC0));
    assert_eq!(v.right_stick, (0x7F, 0x60));

    // 线性扳机 0..255
    assert_eq!(v.l2, 0x7F);
    assert_eq!(v.r2, 0x00);

    // IMU 原始值:yaw 的 int16 不连续(低=byte18、高=byte20)
    assert_eq!(v.gyro_pitch, -1006);
    assert_eq!(v.gyro_yaw, -3788);
    assert_eq!(v.gyro_roll, -21555);
    assert_eq!(v.accel, [840, -356, 800]);
}

#[test]
fn neutral_frame_decodes_to_all_released() {
    let mut f = [0u8; 32];
    f[0] = INPUT_REPORT_ID;
    f[21] = 0x7F; // 左摇杆中心
    f[17] = 0x7F; // 右摇杆中心
    let v = decode_input(&f).expect("全零输入帧合法");
    assert!(!v.dpad_up && !v.a && !v.home);
    assert_eq!(v.paddles, [false; 4]);
    assert_eq!(v.gyro_yaw, 0);
    assert_eq!(v.accel, [0, 0, 0]);
}

#[test]
fn rejects_non_input_frames() {
    let mut f = sample_frame();
    f[0] = 0x05; // 别的 report id(如命令回显帧走 0x04,但 0x05 输出报告不该当输入)
    assert!(decode_input(&f).is_none(), "report id 非 0x04 应拒绝");

    // 短帧(hidraw 只会整报投递,防御性拒绝)
    let short = &sample_frame()[..INPUT_REPORT_LEN - 1];
    assert!(decode_input(short).is_none(), "不足 32 字节应拒绝");

    // 空帧
    assert!(decode_input(&[]).is_none());
}

#[test]
fn distinguishes_command_reply_frames_from_input() {
    // byte 15 是命令回显位;参考实现按已知命令号集合判别,
    // 命令应答混在 0x04 输入流里,中继必须跳过(上电初期只有应答没有流)。
    let echo_ids = [0xECu8, 0xEB, 0xEA, 0xE7, 0xE5, 0x33, 0x11];
    for id in echo_ids {
        let mut f = sample_frame();
        f[15] = id;
        assert!(
            is_command_reply(&f),
            "byte 15 = 0x{id:02X} 应判为命令应答帧"
        );
    }

    // 普通输入帧:byte 15 是 accel Z 低字节,不在回显集合里
    let f = sample_frame();
    assert!(!is_command_reply(&f), "byte 15 = 0x20 是普通输入帧");

    // 不成帧的字节不判回显
    assert!(!is_command_reply(&[0x04, 0xEC]));
    assert!(!is_command_reply(&[]));
}
