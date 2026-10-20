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
    debug_assert!(s.len() % 2 == 0);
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
        0x05 => neutral_calibration(&unhex(FEATURE_BLOB_05_HEX)),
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
