//! 虚拟 DualSense(Edge)侧协议:报表描述符、feature report blob、
//! 输入报文编码(见 [`DsInputState`])。
//!
//! 描述符与 feature blob 是**真机捕获的字节**,逐字照抄参考实现
//! `_ds5/ds5_usb.py`(授权链:inputtino(MIT, Games on Whales)→
//! openflydigi(MIT, Mikalai Kaliaha)→ flydigi-apex4-linux(MIT),
//! 见仓库 NOTICE),不可重建或"修正":
//! - 内核 hid-playstation 逐字节比较描述符、按精确长度检查 feature 应答
//!   (`expected 20 got 19` 即一字之差导致 probe detach);
//! - feature blob 存储不含 report id,应答时恰好前缀一次
//!   (inputtino 的副本自带 id,再前缀一次会整体错位一字)。

/// Sony 交互娱乐的 USB vendor id(虚拟 DualSense 冒充目标)。
pub fn sony_vendor_id() -> u32 {
    0x054C
}

/// 普通 DualSense 的 product id。
pub fn product_id_dualsense() -> u32 {
    0x0CE6
}

/// DualSense Edge 的 product id。Edge 与普通版对内核的全部差异:
/// 换此 id(hid-playstation 只凭它置 `is_edge`)+ 输入报文偏移 10 的
/// bits 4–7(四背键),feature report 与描述符完全不变。
pub fn product_id_dualsense_edge() -> u32 {
    0x0DF2
}

/// 真 DualSense 的 289 字节报表描述符(hex 原文照抄,运行时解码)。
const REPORT_DESCRIPTOR_HEX: &str = concat!(
    "05010905a1018501093009310932093509330934150026ff0075089506810206",
    "00ff09209501810205010939150025073500463b016514750495018142650005",
    "091901290f150025017501950f81020600ff0921950d81020600ff0922150026",
    "ff0075089534810285020923952f9102850509339528b10285080934952fb102",
    "850909249513b102850a0925951ab102850b09419529b102850c09429529b102",
    "85200926953fb102852109279504b10285220940953fb10285800928953fb102",
    "85810929953fb1028582092a9509b1028583092b953fb1028584092c953fb102",
    "8585092d9502b10285a0092e9501b10285e0092f953fb10285f00930953fb102",
    "85f10931953fb10285f20932950fb10285f40935953fb10285f509369503b102",
    "c0",
);

/// feature report blob(hex 原文照抄,**不含** report id)。
const FEATURE_BLOB_05_HEX: &str =
    "00000a00000092226edd8a228add8a2276dd1c021c020320f8dfe51fe7dff21fe4df0a0000000000";
const FEATURE_BLOB_09_HEX: &str = "74e7d63a53350825001e00ee74d0bc00000000";
const FEATURE_BLOB_0B_HEX: &str =
    "74e7d63a5335082500011e00ee74d0bc001e00ee74d0bc0000000000000000000000000000000000";
const FEATURE_BLOB_20_HEX: &str = "4a756c202034203230323531303a33383a343003000b00110800002a001001014802000000000000000000030006000001000300101003000600000000000000";

fn unhex(s: &str) -> Vec<u8> {
    debug_assert!(s.len().is_multiple_of(2));
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).expect("常量 hex 合法"))
        .collect()
}

/// 真 DualSense 的 289 字节报表描述符(逐字节照抄,主机会比较)。
pub fn report_descriptor() -> Vec<u8> {
    unhex(REPORT_DESCRIPTOR_HEX)
}

/// 某个 feature report 的应答字节:**report id 恰好前缀一次**,
/// 长度即内核期望的精确值(0x05→41、0x09→20、0x0B→41、0x20→65)。
///
/// 0x05(陀螺仪/加速度计校准)以归零重写后的 blob 应答(见
/// [`neutral_calibration`]),其余原样。未存储的 report number 返回
/// `None`,由中继以 `-EINVAL` 应答。
pub fn served_feature_report(rnum: u8) -> Option<Vec<u8>> {
    let blob = match rnum {
        0x05 => served_calibration_blob(),
        0x09 => unhex(FEATURE_BLOB_09_HEX),
        0x0B => unhex(FEATURE_BLOB_0B_HEX),
        0x20 => unhex(FEATURE_BLOB_20_HEX),
        _ => return None,
    };
    let mut report = Vec::with_capacity(1 + blob.len());
    report.push(rnum);
    report.extend_from_slice(&blob);
    Some(report)
}

/// 服务给内核的 0x05 校准 blob(**不含** report id),即中性重写后的
/// 版本——中继发进 DS 输入报文的传感器 raw 要用同一份 blob 的尺度
/// 换算(见 [`crate::calibration::ds_calibration`]),两边才成对。
pub fn served_calibration_blob() -> Vec<u8> {
    neutral_calibration(&unhex(FEATURE_BLOB_05_HEX))
}

/// 把捕获的校准 blob 重写为"偏移归零、尺度不变"的版本。
///
/// 捕获 blob 带着那台真机的传感器偏移(本 blob 有一个 yaw bias 10):
/// 内核读 0x05 时丢弃 bias 字段,但 **SDL 不丢**——它自己按
/// `(value - bias) * sensitivity` 计算,照抄会把别人的偏移交给游戏
/// (yaw 永久 ~0.6 deg/s 漂移)。规则:偏移字段(0,2,4)清零;
/// 六个 plus/minus 对(gyro (6,8)/(10,12)/(14,16)、accel
/// (22,24)/(26,28)/(30,32))改成 `±half`,`half = (|plus|+|minus|)//2`
/// ——span 不变、零点居中,换算因子从同一 blob 推导所以自动保持一致。
pub fn neutral_calibration(blob: &[u8]) -> Vec<u8> {
    let mut out = blob.to_vec();
    let s16 = |b: &[u8], i: usize| i16::from_le_bytes([b[i], b[i + 1]]);
    let set_s16 = |b: &mut [u8], i: usize, v: i16| {
        b[i..i + 2].copy_from_slice(&v.to_le_bytes());
    };

    for i in [0usize, 2, 4] {
        set_s16(&mut out, i, 0); // gyro bias 三轴
    }
    for &(plus, minus) in &[
        (6usize, 8usize),
        (10, 12),
        (14, 16), // gyro span
        (22, 24),
        (26, 28),
        (30, 32), // accel span
    ] {
        let half = ((s16(blob, plus).unsigned_abs() + s16(blob, minus).unsigned_abs()) / 2) as i16;
        set_s16(&mut out, plus, half);
        set_s16(&mut out, minus, -half);
    }
    out
}

// ---------------------------------------------------------------------------
// 输出报文(rumble;report id 0x02 USB / 0x31 BT)
// ---------------------------------------------------------------------------

/// USB 形态输出报文的 report id。
pub const OUTPUT_REPORT_USB: u8 = 0x02;
/// 蓝牙形态输出报文的 report id(CRC 前多一字节,字段整体后移一位)。
pub const OUTPUT_REPORT_BT: u8 = 0x31;

/// flag0:双马达电平有效。
pub const FLAG0_MOTOR: u8 = 0x01;
/// flag0:用 rumble 而非 haptics(单设 0x02 的游戏也有效)。
pub const FLAG0_USE_RUMBLE_NOT_HAPTICS: u8 = 0x02;
/// flag0:右扳机效果位(参数区 base+10..21)。
pub const FLAG0_RIGHT_TRIGGER: u8 = 0x04;
/// flag0:左扳机效果位(参数区 base+21..32)。
pub const FLAG0_LEFT_TRIGGER: u8 = 0x08;
/// flag2:兼容震动位(位于 `base+38`)。
pub const FLAG2_COMPATIBLE_VIBRATION: u8 = 0x04;

/// 解码输出报文里的双马达电平,返回 `(左, 右)`。
///
/// 有效条件是**位掩码**判定(实测:Flydigi 固件接受 flag0 恰为 1、2 或 3;
/// 只测 0x01 会漏掉只设 0x02 的游戏,掩码判定还保证同一报告带扳机位时
/// 电机数据仍生效)。非输出报文 id、截断、无有效位的报告返回 `None`——
/// "报告里没有 rumble 信息"与"rumble 为零"是两回事,后者是有效停止。
pub fn parse_rumble(data: &[u8]) -> Option<(u8, u8)> {
    let base = output_base(data)?;
    // 参考实现 parse_output 的截断门槛:len < base+32 一律无信息
    if data.len() < base + 32 {
        return None;
    }
    let flag0 = data[base];
    let motor_right = data[base + 2];
    let motor_left = data[base + 3];
    let flag2 = if data.len() > base + 38 {
        data[base + 38]
    } else {
        0
    };
    let valid = flag0 & (FLAG0_MOTOR | FLAG0_USE_RUMBLE_NOT_HAPTICS) != 0
        || flag2 & FLAG2_COMPATIBLE_VIBRATION != 0;
    valid.then_some((motor_left, motor_right))
}

/// 输出报文的字段基准偏移:USB `0x02` 为 1、BT `0x31` 为 2
/// (BT 报文在 report id 后多一字节 CRC);其余 report id 不是输出报文。
fn output_base(data: &[u8]) -> Option<usize> {
    match data.first() {
        Some(&OUTPUT_REPORT_USB) => Some(1),
        Some(&OUTPUT_REPORT_BT) => Some(2),
        _ => None,
    }
}

/// 这份输出报文是不是 Steam 式的"停止报文"。
///
/// 正常停止带电机有效位 + 双电平为零,[`parse_rumble`] 本来就能看见;
/// Steam 发的是另一种:**完全无有效位**(flag0=0、flag1=0)**且双电机
/// 为零**。按字面读它是"无信息",最后一档电平就会永远留着——这是参考
/// 实现实测"震动比 Steam、手柄关机、重连都活得久"的根因。带其他有效位
/// (lightbar、mic LED)而电机为零的报告**不是**停止:那是长震动中段的
/// 合法更新,误判会把效果拦腰砍断。
pub fn is_rumble_stop(data: &[u8]) -> bool {
    let Some(base) = output_base(data) else {
        return false;
    };
    if data.len() < base + 4 {
        return false;
    }
    let (flag0, flag1) = (data[base], data[base + 1]);
    let motors = data[base + 2] != 0 || data[base + 3] != 0;
    flag0 == 0 && flag1 == 0 && !motors
}

// ---------------------------------------------------------------------------
// 输入报文(report id 0x01,64 字节)
// ---------------------------------------------------------------------------

/// 报文总长。
pub const INPUT_REPORT_LEN: usize = 64;
/// 摇杆中位。
pub const AXIS_NEUTRAL: u8 = 0x80;

// buttons0(报文偏移 8 的高 nibble)
pub const SQUARE: u8 = 0x10;
pub const CROSS: u8 = 0x20;
pub const CIRCLE: u8 = 0x40;
pub const TRIANGLE: u8 = 0x80;
// buttons1(偏移 9)
pub const L1: u8 = 0x01;
pub const R1: u8 = 0x02;
pub const L2: u8 = 0x04;
pub const R2: u8 = 0x08;
pub const CREATE: u8 = 0x10;
pub const OPTIONS: u8 = 0x20;
pub const L3: u8 = 0x40;
pub const R3: u8 = 0x80;
// buttons2(偏移 10;bits 4–7 为 Edge 专属)
pub const PS_HOME: u8 = 0x01;
pub const TOUCHPAD: u8 = 0x02;
pub const MIC_MUTE: u8 = 0x04;
pub const EDGE_FN1: u8 = 0x10;
pub const EDGE_FN2: u8 = 0x20;
pub const EDGE_PADDLE_LEFT: u8 = 0x40;
pub const EDGE_PADDLE_RIGHT: u8 = 0x80;

/// hat/dpad 编码(N=0 起顺时针,中性 8)。
pub const HAT_N: u8 = 0;
pub const HAT_NE: u8 = 1;
pub const HAT_E: u8 = 2;
pub const HAT_SE: u8 = 3;
pub const HAT_S: u8 = 4;
pub const HAT_SW: u8 = 5;
pub const HAT_W: u8 = 6;
pub const HAT_NW: u8 = 7;
pub const HAT_NEUTRAL: u8 = 8;

/// 把 dpad 两轴(-1/0/+1,x 右正、y 下正)编成 DualSense hat 值。
pub fn hat_from_dpad(x: i32, y: i32) -> u8 {
    match (x, y) {
        (0, y) if y < 0 => HAT_N,
        (x, y) if x > 0 && y < 0 => HAT_NE,
        (x, 0) if x > 0 => HAT_E,
        (x, y) if x > 0 && y > 0 => HAT_SE,
        (0, y) if y > 0 => HAT_S,
        (x, y) if x < 0 && y > 0 => HAT_SW,
        (x, 0) if x < 0 => HAT_W,
        (x, y) if x < 0 && y < 0 => HAT_NW,
        _ => HAT_NEUTRAL,
    }
}

/// DualSense 输入报文的可变状态;按需 [`Self::pack`] 成 64 字节。
///
/// IMU 字段在工单 04 之前保持 0(时间戳同样);电量恒报满格
/// (charge 10 / BATTERY_FULL)——真实电量来自命令通道,属后续工单。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DsInputState {
    /// 左摇杆 (X, Y),0..255、`0x80` 中心。
    pub left: (u8, u8),
    /// 右摇杆 (X, Y)。
    pub right: (u8, u8),
    /// L2 模拟量 0..255。
    pub l2: u8,
    /// R2 模拟量 0..255。
    pub r2: u8,
    /// dpad hat 值(见 [`hat_from_dpad`])。
    pub hat: u8,
    /// 面键(高 nibble:square/cross/circle/triangle)。
    pub buttons0: u8,
    /// L1/R1/L2/R2/Create/Options/L3/R3。
    pub buttons1: u8,
    /// PS/touchpad/mic mute + Edge bits 4–7(FN1/FN2/左右背键)。
    pub buttons2: u8,
    /// 每帧自增的序号(u8 回绕)。
    pub seq: u8,
    /// 陀螺仪 raw(工单 04 填充)。
    pub gyro: [i16; 3],
    /// 加速度计 raw(工单 04 填充)。
    pub accel: [i16; 3],
    /// 传感器时间戳(u32 LE;单位 ⅓ µs,内核把增量除以 3——留 0 会让
    /// motion 设备看起来死了,因子错则一切积分量错缩放)。
    pub sensor_timestamp: u32,
}

impl DsInputState {
    /// 全部松开、摇杆居中的状态。
    pub fn neutral() -> Self {
        Self {
            left: (AXIS_NEUTRAL, AXIS_NEUTRAL),
            right: (AXIS_NEUTRAL, AXIS_NEUTRAL),
            l2: 0,
            r2: 0,
            hat: HAT_NEUTRAL,
            buttons0: 0,
            buttons1: 0,
            buttons2: 0,
            seq: 0,
            gyro: [0; 3],
            accel: [0; 3],
            sensor_timestamp: 0,
        }
    }

    /// 打包成输入报文并把序号 +1。
    pub fn pack(&mut self) -> [u8; INPUT_REPORT_LEN] {
        let clamp16 = |v: i16| v.clamp(-32768, 32767);
        let mut report = [0u8; INPUT_REPORT_LEN];
        report[0] = 0x01; // report id
        report[1] = self.left.0;
        report[2] = self.left.1;
        report[3] = self.right.0;
        report[4] = self.right.1;
        report[5] = self.l2;
        report[6] = self.r2;
        report[7] = self.seq;
        report[8] = (self.hat & 0x0F) | (self.buttons0 & 0xF0);
        report[9] = self.buttons1;
        report[10] = self.buttons2;
        for (i, value) in self.gyro.iter().enumerate() {
            report[16 + i * 2..18 + i * 2].copy_from_slice(&clamp16(*value).to_le_bytes());
        }
        for (i, value) in self.accel.iter().enumerate() {
            report[22 + i * 2..24 + i * 2].copy_from_slice(&clamp16(*value).to_le_bytes());
        }
        report[28..32].copy_from_slice(&self.sensor_timestamp.to_le_bytes());
        // 触摸点无接触:contact 字节 bit7 置位即"无接触"
        report[33] = 0x80;
        report[37] = 0x80;
        // 电量低 nibble(0–10)满格、高 nibble BATTERY_FULL(0x02)
        report[53] = 10 | (0x02 << 4);
        report[54] = 0x0C; // 参考实现固定写 0x0C
        self.seq = self.seq.wrapping_add(1);
        report
    }
}
