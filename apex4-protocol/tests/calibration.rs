//! IMU 校准常数守卫测试(spec Testing Decisions #1 的"照抄守卫")。
//!
//! 这些数字由真机测量得到(614k 静置样本的椭球拟合、365°/359° 重力
//! 扫锚定、两次整圈手转),**逐字照抄** PROTOCOL.md 的 Calibration 章,
//! 禁止"顺手修正"或四舍五入到好看。期望值全部是文档里的独立字面量,
//! 不是复述实现。

use apex4_protocol::calibration::{
    ACCEL_BIAS, ACCEL_LSB_PER_G, GYRO_DEG_PER_LSB, GYRO_SIGN_PITCH, GYRO_SIGN_YAW, ImuConfig,
    pad_to_physical,
};
use apex4_protocol::vendor_input::decode_input;

/// 合成一帧只带 IMU 字段的 vendor 输入(布局同 tests/vendor_input.rs)。
/// gyro:pitch [26:27]、roll [29:30]、yaw 低半 [18] 高半 [20];
/// accel [11:17] 三个 int16 LE。
fn imu_frame(pitch: i16, yaw: i16, roll: i16, accel: [i16; 3]) -> [u8; 32] {
    let mut f = [0u8; 32];
    f[0] = 0x04;
    f[11..13].copy_from_slice(&accel[0].to_le_bytes());
    f[13..15].copy_from_slice(&accel[1].to_le_bytes());
    f[15..17].copy_from_slice(&accel[2].to_le_bytes());
    f[18] = yaw.to_le_bytes()[0];
    f[20] = yaw.to_le_bytes()[1];
    f[26..28].copy_from_slice(&pitch.to_le_bytes());
    f[29..31].copy_from_slice(&roll.to_le_bytes());
    f
}

#[test]
fn resting_frame_reads_zero_gyro_and_flat_gravity() {
    // PROTOCOL.md 实测事实:静置 30 秒 27926 帧陀螺仪**精确为零**;
    // 平放脸朝上时重力落在加速度计 Z 上(Y 的弧形底面后仰 ≈7°,
    // 读约 +0.12 g)。这帧的期望值来自参考实现 legacy.py 的 Reading
    // 输出(独立 oracle),不是复述本实现。
    let input = decode_input(&imu_frame(0, 0, 0, [0, -2, 805])).unwrap();
    let reading = pad_to_physical(&input, &ImuConfig::default());

    assert_eq!(reading.gyro_deg_s, [0.0, 0.0, 0.0], "静置陀螺仪精确为零");
    assert_eq!(reading.accel_g[0], 0.007700075738449885); // (0−(−6.1))/792.2
    assert_eq!(reading.accel_g[1], 0.119477286869944); // (−2−(−98.0))/803.5 ≈ +0.12 g
    assert_eq!(reading.accel_g[2], 0.9997475385003787); // (805−13.0)/792.2 ≈ 1 g
}

#[test]
fn moving_frame_golden_matches_the_reference_chain() {
    // 期望值逐字段来自参考实现 legacy.py Reading(符号含 roll 默认 −1):
    // gyro = GYRO_SIGN[axis] * raw * GYRO_DEG_PER_LSB[axis]
    // accel = (raw − ACCEL_BIAS[i]) / ACCEL_LSB_PER_G[i]
    let input = decode_input(&imu_frame(1000, -500, 1000, [872, 705, -1])).unwrap();
    let reading = pad_to_physical(&input, &ImuConfig::default());

    assert_eq!(reading.gyro_deg_s, [377.0, -200.0, -114.0]);
    assert_eq!(
        reading.accel_g,
        [1.1084322140873517, 0.9993777224642191, -0.01767230497349154]
    );
}

#[test]
fn calibration_constants_match_protocol_md_verbatim() {
    // PROTOCOL.md "Calibration > Gyroscope" 表:
    // pitch(绕X) 0.377、yaw(绕Z) 0.400、roll(绕Y) 0.114 deg/s per LSB,
    // 三轴不共尺度(roll 比另两轴细 3.3×)。
    assert_eq!(GYRO_DEG_PER_LSB, (0.377, 0.400, 0.114));

    // PROTOCOL.md "Calibration > Accelerometer" 表(X, Y, Z):
    // 792.2 / 803.5 / 792.2 LSB per g;零偏 −6.1 / −98.0 / +13.0。
    // 不是 Vader 3 Pro 的 4096,也不是三轴共一个尺度。
    assert_eq!(ACCEL_LSB_PER_G, (792.2, 803.5, 792.2));
    assert_eq!(ACCEL_BIAS, (-6.1, -98.0, 13.0));
}

#[test]
fn gyro_signs_are_the_reference_defaults_with_roll_runtime_configurable() {
    // 符号是游戏/Steam gyro-to-mouse 里实测的经验值,不是推导:
    // pitch +(向上瞄准向上看)、yaw +(光标跟随)——已确认;
    // roll −:文档间矛盾(PROTOCOL.md 标 unconfirmed,参考实现注释称
    // 游戏里确认过),保守立场 = 参考实现 GYRO_SIGN 默认 −1,
    // 并做成运行时配置项(ImuConfig::roll_sign)待实机裁决。
    assert_eq!(GYRO_SIGN_PITCH, 1.0);
    assert_eq!(GYRO_SIGN_YAW, 1.0);
    assert_eq!(
        ImuConfig::default().roll_sign,
        -1.0,
        "默认 roll 符号 = 参考实现 GYRO_SIGN[\"roll\"]"
    );
}
