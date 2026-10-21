//! 校准 blob(0x05)中性重写的金样本测试。
//!
//! 期望值从参考实现的捕获 blob 逐字段**手算**(偏移清零、
//! plus/minus 对改 ±(|p|+|m|)//2),不是复述实现;
//! 原 blob 的关键事实(yaw bias 10、accel 跨度 ≈2×8192)与
//! DUALSENSE.md 记载互相印证。

use lfd_station_protocol::dualsense::{neutral_calibration, served_feature_report};

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).expect("合法 hex"))
        .collect()
}

/// 参考实现 ds5_usb.py 捕获的 0x05 blob(40 字节,不含 report id)。
const CAPTURED_BLOB_HEX: &str =
    "00000a00000092226edd8a228add8a2276dd1c021c020320f8dfe51fe7dff21fe4df0a0000000000";

fn s16(b: &[u8], i: usize) -> i16 {
    i16::from_le_bytes([b[i], b[i + 1]])
}

#[test]
fn captured_blob_carries_the_documented_yaw_bias() {
    // 独立事实检查:DUALSENSE.md 记载该捕获 blob 带 yaw bias 10,
    // 加速度计跨度 ≈ 2×8192(8192 raw/g)。blob 偏移 2 = yaw bias。
    let blob = unhex(CAPTURED_BLOB_HEX);
    assert_eq!(blob.len(), 40);
    assert_eq!(s16(&blob, 2), 10, "文档记载的 yaw bias 10");
    let accel_span = s16(&blob, 22) - s16(&blob, 24);
    assert!(
        (accel_span - 16384).abs() < 16,
        "accel 跨度≈16384,实际 {accel_span}"
    );
}

#[test]
fn neutral_rewrite_zeroes_biases_and_symmetrises_spans() {
    let neutral = neutral_calibration(&unhex(CAPTURED_BLOB_HEX));
    assert_eq!(neutral.len(), 40);

    // 偏移字段(blob 偏移 0,2,4)全部清零;尺度字段保持
    assert_eq!(s16(&neutral, 0), 0);
    assert_eq!(s16(&neutral, 2), 0, "yaw bias 10 应被清零");
    assert_eq!(s16(&neutral, 4), 0);

    // gyro plus/minus 对 (6,8),(10,12),(14,16):
    // 原值 (8850,-8850) 已对称 → 原样;(8842,-8822) → ±8832;
    // (8842,-8842) 已对称 → 原样
    assert_eq!((s16(&neutral, 6), s16(&neutral, 8)), (8850, -8850));
    assert_eq!((s16(&neutral, 10), s16(&neutral, 12)), (8832, -8832));
    assert_eq!((s16(&neutral, 14), s16(&neutral, 16)), (8842, -8842));

    // accel plus/minus 对 (22,24),(26,28),(30,32):
    // 原值 (8195,-8200)/(8165,-8217)/(8178,-8220) → 各 ±half,除法向下取整
    assert_eq!((s16(&neutral, 22), s16(&neutral, 24)), (8197, -8197));
    assert_eq!((s16(&neutral, 26), s16(&neutral, 28)), (8191, -8191));
    assert_eq!((s16(&neutral, 30), s16(&neutral, 32)), (8199, -8199));

    // 换算速度字段(18,20)与尾部(33 起)不属于偏移/跨度,逐字节不动
    let original = unhex(CAPTURED_BLOB_HEX);
    assert_eq!(&neutral[18..22], &original[18..22]);
    assert_eq!(&neutral[33..], &original[33..]);
}

#[test]
fn served_0x05_report_carries_the_neutral_blob() {
    // 应答 = [0x05] + 中性 blob(偏移字节应为全零,验证"前缀一次"
    // 后 blob 起始位置即偏移字段)
    let report = served_feature_report(0x05).expect("0x05 应答");
    assert_eq!(report.len(), 41);
    assert_eq!(&report[1..7], &[0, 0, 0, 0, 0, 0], "偏移字段在应答里全零");
    assert_eq!(
        &report[1..],
        &neutral_calibration(&unhex(CAPTURED_BLOB_HEX))[..]
    );
}
