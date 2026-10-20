//! IMU 校准:Apex 4 pad 侧测量常数,与 pad 原始读数 → 物理单位的换算。
//!
//! 常数**逐字照抄** `flydigi-apex4-linux/docs/PROTOCOL.md` 的 Calibration
//! 章与参考实现 `legacy.py`(真机测量所得,见各常数的出处注释);
//! `tests/calibration.rs` 有照抄守卫测试钉住它们,禁止"顺手修正"。
//! DS 侧(虚拟 DualSense)的换算因子从服务的 0x05 校准 blob 推导,
//! 见 [`crate::dualsense::neutral_calibration`] 与本模块后半部分。

/// pad 侧陀螺仪尺度(deg/s per LSB),顺序 (pitch, yaw, roll)。
///
/// 出处:PROTOCOL.md Calibration > Gyroscope——pitch 0.377 由加速度计
/// 扫过重力的 365° 锚定、roll 0.114 由 359° 锚定、yaw 0.400 由慢/快
/// 两次整圈手转(相差 <2%,固件不削顶)。**三轴不共尺度**。
pub const GYRO_DEG_PER_LSB: (f64, f64, f64) = (0.377, 0.400, 0.114);

/// pad 侧加速度计尺度(LSB per g),顺序 (X, Y, Z)。
///
/// 出处:轴对齐椭球拟合,614k 静置样本 × 3 次独立采集,唯一约束
/// "重力任何姿态等长",残差 |a| = 1.0000(标准差 0.0024)。
/// 不是 Vader 3 Pro 的 4096,也不是三轴共一个尺度。
pub const ACCEL_LSB_PER_G: (f64, f64, f64) = (792.2, 803.5, 792.2);

/// pad 侧加速度计零偏(LSB),顺序 (X, Y, Z)。
///
/// Y 的 −98 意味着 pad 平放(弧形底面让它后仰约 7°)时 Y 读约 +0.12 g
/// ——那是真实姿态,不是要扣除的误差。
pub const ACCEL_BIAS: (f64, f64, f64) = (-6.1, -98.0, 13.0);

/// gyro pitch 符号:游戏内实测(推导符号下"向上瞄准向下看")。
pub const GYRO_SIGN_PITCH: f64 = 1.0;
/// gyro yaw 符号:Steam gyro-to-mouse 光标方向实测。
pub const GYRO_SIGN_YAW: f64 = 1.0;

/// IMU 换算的运行时配置。
///
/// 只有 roll 符号进配置:文档间矛盾(PROTOCOL.md 符号表标 roll
/// **unconfirmed**,参考实现注释却称游戏里确认过),保守立场取参考
/// 实现 [`GYRO_SIGN`](legacy.py) 的默认 −1、留运行时翻转的口子,
/// 待实机裁决(调研笔记 08 #1)。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ImuConfig {
    /// gyro roll 符号,+1.0 或 −1.0;默认 −1.0(参考实现)。
    pub roll_sign: f64,
}

impl Default for ImuConfig {
    fn default() -> Self {
        Self { roll_sign: -1.0 }
    }
}

/// 一帧 pad IMU 读数换算成的物理单位。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ImuReading {
    /// 陀螺仪 (pitch, yaw, roll),deg/s,已含符号。
    pub gyro_deg_s: [f64; 3],
    /// 加速度计 (X, Y, Z),g。
    pub accel_g: [f64; 3],
}

/// pad 原始读数 → 物理单位(参考实现 `legacy.py` 的 `Reading` 换算链):
///
/// - gyro:`sign[axis] * raw * GYRO_DEG_PER_LSB[axis]`(符号是游戏里
///   实测的经验值,不是推导——pad 自身陀螺/加速度计轴系互不一致,
///   推导符号两次把方向搞反,见 PROTOCOL.md Calibration 章);
/// - accel:`(raw[i] − ACCEL_BIAS[i]) / ACCEL_LSB_PER_G[i]`。
pub fn pad_to_physical(input: &crate::vendor_input::VendorInput, config: &ImuConfig) -> ImuReading {
    let scales = GYRO_DEG_PER_LSB;
    let lsb_per_g = ACCEL_LSB_PER_G;
    let bias = ACCEL_BIAS;
    let signs = [GYRO_SIGN_PITCH, GYRO_SIGN_YAW, config.roll_sign];
    let raw_gyro = [input.gyro_pitch, input.gyro_yaw, input.gyro_roll];
    let gyro_deg_s = [
        signs[0] * raw_gyro[0] as f64 * scales.0,
        signs[1] * raw_gyro[1] as f64 * scales.1,
        signs[2] * raw_gyro[2] as f64 * scales.2,
    ];
    let accel_g = [
        (input.accel[0] as f64 - bias.0) / lsb_per_g.0,
        (input.accel[1] as f64 - bias.1) / lsb_per_g.1,
        (input.accel[2] as f64 - bias.2) / lsb_per_g.2,
    ];
    ImuReading {
        gyro_deg_s,
        accel_g,
    }
}

// ---------------------------------------------------------------------------
// DS 侧:从服务的(中性)0x05 校准 blob 推导换算因子
// ---------------------------------------------------------------------------

/// 虚拟 DualSense 侧的传感器换算因子,**从服务的 0x05 blob 推导而得,
/// 不硬编码**(inputtino 的老注释写 10000 raw/g 是错的,blob 本身给出
/// ≈8192)。镜像内核 `ds_get_calibration_data()` 的算法,期望值与参考
/// 实现 `calibration_factors()` 一致。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DsCalibration {
    /// 每轴 raw per deg/s(本 blob ≈16.4,即 1 deg/s ≈ 16.4 raw)。
    pub gyro_raw_per_deg_s: [f64; 3],
    /// 每轴 raw per g(本 blob ≈8192)。
    pub accel_raw_per_g: [f64; 3],
    /// DS 侧加速度计偏移(raw)——中性重写后恒 0,但按算法推导而非
    /// 假定,与参考实现同形。
    pub accel_bias: [i32; 3],
}

/// 从**服务给内核的**(即中性重写后的)0x05 blob 推导 DS 侧因子。
///
/// gyro 每轴:`(|plus−bias|+|minus−bias|)/speed_2x`,其中
/// `speed_2x = s16(18)+s16(20)`(本 blob = 540+540 = 1080);
/// accel 每轴:`(range_2g/2, plus − range_2x/2 向下取整)`,
/// `range_2g = plus − minus`。blob 不含 report id,偏移即 blob 内偏移。
pub fn ds_calibration() -> DsCalibration {
    let blob = crate::dualsense::served_calibration_blob();
    let s16 = |i: usize| i16::from_le_bytes([blob[i], blob[i + 1]]);

    let bias = [s16(0), s16(2), s16(4)];
    let plus = [s16(6), s16(10), s16(14)];
    let minus = [s16(8), s16(12), s16(16)];
    let speed_2x = s16(18) + s16(20);
    let gyro_raw_per_deg_s = std::array::from_fn(|i| {
        if speed_2x == 0 {
            0.0
        } else {
            ((plus[i] - bias[i]).unsigned_abs() + (minus[i] - bias[i]).unsigned_abs()) as f64
                / speed_2x as f64
        }
    });

    let mut accel_raw_per_g = [0.0; 3];
    let mut accel_bias = [0; 3];
    for i in 0..3 {
        let p = s16(22 + i * 4);
        let m = s16(24 + i * 4);
        let range_2g = p - m;
        accel_raw_per_g[i] = range_2g as f64 / 2.0;
        accel_bias[i] = p as i32 - (range_2g as i32).div_euclid(2);
    }
    DsCalibration {
        gyro_raw_per_deg_s,
        accel_raw_per_g,
        accel_bias,
    }
}

// ---------------------------------------------------------------------------
// 物理单位 → DS 输入报文 raw(轴映射)
// ---------------------------------------------------------------------------

/// 映射进 DS 输入报文偏移 16..28 的传感器 raw 值。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DsImuRaw {
    /// 陀螺仪三轴 raw(报文偏移 16..22,顺序即 DS 硬件序)。
    pub gyro: [i16; 3],
    /// 加速度计三轴 raw(报文偏移 22..28)。
    pub accel: [i16; 3],
}

/// 轴映射:pad 的 (pitch, yaw, roll) → DS 陀螺仪三轴,恒等(参考实现
/// 默认 `gyro_map = "pitch,yaw,roll"`);pad 的 X/Z/Y → DS 加速度计
/// (X, Y, Z),即参考实现默认 `accel_map = "-x,z,y"`。
///
/// 加速度计映射的理由(参考实现注释):SDL 把真 DualSense 的传感器轴
/// 按硬件序交给游戏(+X 右、+Y 上——静置读 +1 g、+Z 朝玩家),而
/// Apex 4 平放脸朝上时重力落在它的 Z 上 → pad Z 是"上"轴,进 DS 的
/// Y;剩下两个符号源自校准姿势的标记而非测量。
const ACCEL_MAP: [(usize, f64); 3] = [(0, -1.0), (2, 1.0), (1, 1.0)];

/// 物理单位 → DS 输入报文 raw(参考实现 `apex4-ds5` 主循环的映射):
///
/// - `ds_gyro[dst] = round(gyro_deg_s[dst] * gyro_raw_per_deg_s[dst])`
///   (gyro 恒等映射,符号已在 [`pad_to_physical`] 里进了物理量);
/// - `ds_accel[dst] = round(accel_g[src] * sign * accel_raw_per_g[dst])
///   + accel_bias[dst]`(先乘尺度再加 DS 侧 bias;中性 blob 下 bias 为 0)。
///
/// 舍入:Python 参考用 banker's rounding,Rust `f64::round` 为四舍五入
/// (半数远离零)——只在与精确 .5 相差一个 ulp 时可分,这些不可通约
/// 的尺度实际打不到那里。超界就地饱和到 i16(参考实现的 struct.pack
/// 在这里会抛错,饱和是移植的防御选择,与 `DsInputState::pack` 同界)。
pub fn physical_to_ds(reading: &ImuReading, ds: &DsCalibration) -> DsImuRaw {
    let to_i16 = |v: f64| v.round().clamp(-32768.0, 32767.0) as i16;
    let gyro = [
        to_i16(reading.gyro_deg_s[0] * ds.gyro_raw_per_deg_s[0]),
        to_i16(reading.gyro_deg_s[1] * ds.gyro_raw_per_deg_s[1]),
        to_i16(reading.gyro_deg_s[2] * ds.gyro_raw_per_deg_s[2]),
    ];
    let accel = std::array::from_fn(|dst| {
        let (src, sign) = ACCEL_MAP[dst];
        to_i16(reading.accel_g[src] * sign * ds.accel_raw_per_g[dst] + ds.accel_bias[dst] as f64)
    });
    DsImuRaw { gyro, accel }
}
