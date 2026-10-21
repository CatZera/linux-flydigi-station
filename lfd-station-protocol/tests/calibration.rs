//! IMU 校准常数守卫测试(spec Testing Decisions #1 的"照抄守卫")。
//!
//! 这些数字由真机测量得到(614k 静置样本的椭球拟合、365°/359° 重力
//! 扫锚定、两次整圈手转),**逐字照抄** PROTOCOL.md 的 Calibration 章,
//! 禁止"顺手修正"或四舍五入到好看。期望值全部是文档里的独立字面量,
//! 不是复述实现。

use lfd_station_protocol::calibration::{
    ACCEL_BIAS, ACCEL_LSB_PER_G, GYRO_DEG_PER_LSB, GYRO_SIGN_PITCH, GYRO_SIGN_YAW, ImuConfig,
    ds_calibration, pad_to_physical, physical_to_ds,
};
use lfd_station_protocol::vendor_input::decode_input;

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
fn ds_factors_derive_from_the_served_neutral_blob() {
    // 期望值从中性 0x05 blob 的金样本对(tests/dualsense_calibration.rs
    // 已钉死)按内核算法手算,与参考实现 calibration_factors() 输出一致:
    // gyro = (|plus−bias|+|minus−bias|)/speed_2x,bias 已归零、
    // speed_2x = s16(18)+s16(20) = 540+540 = 1080:
    //   (8850+8850)/1080、(8832+8832)/1080、(8842+8842)/1080
    // accel = ((plus−minus)/2, plus−(plus−minus)//2),中性对
    // ±8197/±8191/±8199 → bias 全 0(inputtino 注释的 10000 是错的)。
    let ds = ds_calibration();

    assert_eq!(ds.gyro_raw_per_deg_s[0], 17700.0 / 1080.0);
    assert_eq!(ds.gyro_raw_per_deg_s[1], 17664.0 / 1080.0);
    assert_eq!(ds.gyro_raw_per_deg_s[2], 17684.0 / 1080.0);
    // ≈16.37/16.36/16.37 raw/deg/s(笔记 04 §4 的推导值)
    for f in ds.gyro_raw_per_deg_s {
        assert!((16.3..16.4).contains(&f), "gyro 因子应 ≈16.4,得 {f}");
    }

    assert_eq!(ds.accel_raw_per_g, [8197.0, 8191.0, 8199.0]); // ≈8192/g
    assert_eq!(ds.accel_bias, [0, 0, 0], "中性重写后 DS 侧偏移为 0");
}

#[test]
fn physical_units_map_to_ds_raw_golden() {
    // 期望值由参考实现(legacy.py Reading → apex4-ds5 L586-593)独立
    // 运行得出,换算链:ds_gyro[dst] = round(gyro_deg_s[src]*gyro_f[dst]),
    // ds_accel[dst] = round(accel_g[src]*accel_f[dst] + bias[dst]),
    // 默认轴映射 gyro "pitch,yaw,roll" 恒等、accel "-x,z,y"
    // (DS X ← −pad X、DS Y ← pad Z、DS Z ← pad Y)。
    let ds = ds_calibration();

    let moving = decode_input(&imu_frame(1000, -500, 1000, [872, 705, -1])).unwrap();
    let raw = physical_to_ds(&pad_to_physical(&moving, &ImuConfig::default()), &ds);
    assert_eq!(raw.gyro, [6179, -3271, -1867]);
    assert_eq!(raw.accel, [-9086, -145, 8194]);

    // 静置帧:陀螺仪 raw 为 0(不是漂移小常数);平放重力几乎全在
    // DS Y(pad Z,脸朝上)+0.12g 的后仰分量进 DS Z(pad Y)
    let resting = decode_input(&imu_frame(0, 0, 0, [0, -2, 805])).unwrap();
    let raw = physical_to_ds(&pad_to_physical(&resting, &ImuConfig::default()), &ds);
    assert_eq!(raw.gyro, [0, 0, 0]);
    assert_eq!(raw.accel, [-63, 8189, 980]);
}

#[test]
fn roll_sign_config_flips_only_the_roll_axis() {
    // roll 符号是运行时配置项(文档矛盾、未实机裁决):默认 −1,
    // 翻成 +1 只有第三根陀螺仪轴变号。
    let ds = ds_calibration();
    let moving = decode_input(&imu_frame(1000, -500, 1000, [872, 705, -1])).unwrap();

    let flipped = physical_to_ds(
        &pad_to_physical(&moving, &ImuConfig { roll_sign: 1.0 }),
        &ds,
    );
    assert_eq!(flipped.gyro, [6179, -3271, 1867]);
    assert_eq!(flipped.accel, [-9086, -145, 8194], "accel 不随 roll 配置变");
}

#[test]
fn absurd_raw_readings_saturate_instead_of_overflowing() {
    // pad 原始 i16 打满 → 12353 deg/s → DS 侧远超 i16;就地饱和到
    // i16 范围(与 DsInputState::pack 的 clamp 同界:−32768..32767),
    // 不得回绕成反号。
    let ds = ds_calibration();
    let saturated = decode_input(&imu_frame(32767, 32767, 32767, [32767, 32767, 32767])).unwrap();
    let raw = physical_to_ds(&pad_to_physical(&saturated, &ImuConfig::default()), &ds);
    assert_eq!(raw.gyro, [32767, 32767, -32768]);
    assert_eq!(raw.accel, [-32768, 32767, 32767]);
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
