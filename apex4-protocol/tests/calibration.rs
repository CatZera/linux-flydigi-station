//! IMU 校准常数守卫测试(spec Testing Decisions #1 的"照抄守卫")。
//!
//! 这些数字由真机测量得到(614k 静置样本的椭球拟合、365°/359° 重力
//! 扫锚定、两次整圈手转),**逐字照抄** PROTOCOL.md 的 Calibration 章,
//! 禁止"顺手修正"或四舍五入到好看。期望值全部是文档里的独立字面量,
//! 不是复述实现。

use apex4_protocol::calibration::{
    ACCEL_BIAS, ACCEL_LSB_PER_G, GYRO_DEG_PER_LSB, GYRO_SIGN_PITCH, GYRO_SIGN_YAW, ImuConfig,
};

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
