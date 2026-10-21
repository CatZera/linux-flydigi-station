//! DualSense 输出报文(rumble)解码测试。
//!
//! 布局照参考实现 `_ds5/ds5.py` `parse_output`(inputtino ps5.hpp 血统):
//! report id `0x02`(USB,base=1)/ `0x31`(BT,base=2——CRC 前多一字节);
//! flag0 在 `base`、双马达在 `base+2`(右)/`base+3`(左)、flag2 在
//! `base+38`。电机有效条件(实测:Flydigi 固件接受 flag0 恰为 1、2、3,
//! 位掩码判定还让同报告里的扳机位不吞电机数据):
//! flag0 & (MOTOR 0x01 | USE_RUMBLE_NOT_HAPTICS 0x02) 或
//! flag2 & COMPATIBLE_VIBRATION 0x04。
//!
//! Steam"停止报文"判据(参考实现 `is_rumble_stop`,实测教训:Steam 关闭
//! 后发的是**完全无有效位且双电机为零**的报告,严格 flag 检查会把它读成
//! "无信息"而让 rumble 卡死在最后一档):flag0=0 且 flag1=0 且两马达为 0。

use lfd_station_protocol::dualsense::{is_rumble_stop, parse_rumble};

/// 合成一份 USB 形态输出报文(48 字节;真实 USB 输出报文长度,布局同上)。
fn usb_output(flag0: u8, flag1: u8, motor_right: u8, motor_left: u8) -> Vec<u8> {
    let mut report = vec![0u8; 48];
    report[0] = 0x02;
    report[1] = flag0;
    report[2] = flag1;
    report[3] = motor_right;
    report[4] = motor_left;
    report
}

/// 合成一份 BT 形态输出报文(78 字节;字段基准偏移 base=2,CRC 位占 1)。
fn bt_output(flag0: u8, motor_right: u8, motor_left: u8) -> Vec<u8> {
    let mut report = vec![0u8; 78];
    report[0] = 0x31;
    report[1] = 0xA5; // CRC 字节(内容无关)
    report[2] = flag0;
    report[4] = motor_right;
    report[5] = motor_left;
    report
}

#[test]
fn usb_output_report_with_motor_flag_parses_rumble_levels() {
    // 内核 hid-playstation 发 rumble 的典型形态:flag0 MOTOR=0x01。
    // 马达字节顺序是易错点:右马达在 base+2、左马达在 base+3,
    // 返回 (左, 右) ——与物理手柄 05 0F <L> <R> 的参数序一致。
    let rumble = parse_rumble(&usb_output(0x01, 0, 0xC8, 0x64)).expect("MOTOR 位置位即有效");
    assert_eq!(rumble, (0x64, 0xC8), "返回 (左, 右)");
}

#[test]
fn steam_stop_report_is_recognised_despite_no_validity_flags() {
    // Steam 关闭/游戏退出时发的是:flag0=0、flag1=0、双马达为零——
    // 没有任何有效性标志,严格 flag 检查会读成"无信息",rumble 就此
    // 卡死在最后一档(这是参考实现实测过的"震动比 Steam 活得久"根因)。
    let stop = usb_output(0x00, 0x00, 0x00, 0x00);
    assert!(is_rumble_stop(&stop), "无有效位 + 零电机 = 停止报文");
    // 它对 parse_rumble 仍是"无信息"——两种判据各管各的
    assert_eq!(parse_rumble(&stop), None);

    // 普通停止(有效性位置位 + 零电平)不需要特殊判据:它本来就是
    // 一次合法的 rumble 更新,值为零。
    let normal_stop = usb_output(0x01, 0x00, 0x00, 0x00);
    assert_eq!(parse_rumble(&normal_stop), Some((0, 0)));
    assert!(
        !is_rumble_stop(&normal_stop),
        "有有效位的报告不是 Steam 停止报文"
    );
}

#[test]
fn reports_with_other_validity_bits_and_zero_motors_are_not_stops() {
    // 长震动中途的合法更新:带 lightbar/mic LED 等其他有效位而电机为零
    // ——不是停止,把 motors 保持原样(误判会把长效果拦腰砍断)。
    let lightbar_update = usb_output(0x00, 0x02, 0x00, 0x00);
    assert!(!is_rumble_stop(&lightbar_update));
    assert_eq!(
        parse_rumble(&lightbar_update),
        None,
        "对 rumble 而言是无信息"
    );

    // 无有效位但电机非零:非法报文,既不是 rumble 也不是停止
    let stray = usb_output(0x00, 0x00, 0x40, 0x00);
    assert!(!is_rumble_stop(&stray));
    assert_eq!(parse_rumble(&stray), None);
}

#[test]
fn motor_validity_is_a_bitmask_not_an_exact_value_match() {
    // 实测:Flydigi 固件接受 flag0 恰为 1、2、3;只认 0x01 会漏掉只设
    // USE_RUMBLE_NOT_HAPTICS 的游戏。
    assert_eq!(
        parse_rumble(&usb_output(0x02, 0, 0x30, 0x90)),
        Some((0x90, 0x30))
    );
    assert_eq!(
        parse_rumble(&usb_output(0x03, 0, 0x30, 0x90)),
        Some((0x90, 0x30))
    );

    // 同一报告带扳机效果位时电机数据仍生效(精确值匹配会把它挡掉)
    assert_eq!(
        parse_rumble(&usb_output(0x0F, 0, 0xFF, 0x01)),
        Some((0x01, 0xFF))
    );

    // 只有扳机位、无电机位:对 rumble 而言无信息(扳机效果不转发,
    // k2 命令族未知——笔记 08 #15)
    assert_eq!(parse_rumble(&usb_output(0x0C, 0, 0x40, 0x40)), None);

    // flag2 的 COMPATIBLE_VIBRATION 位也使电机生效(位于 base+38)
    let mut compat = usb_output(0x00, 0x00, 0x20, 0x10);
    compat[1 + 38] = 0x04;
    assert_eq!(parse_rumble(&compat), Some((0x10, 0x20)));
}

#[test]
fn bt_output_report_shifts_field_base_by_the_crc_byte() {
    // BT 形态 report id 0x31:字段整体后移一位(base=2)
    assert_eq!(
        parse_rumble(&bt_output(0x01, 0xC8, 0x64)),
        Some((0x64, 0xC8))
    );
    // Steam 停止报文同样跨 USB/BT 两种形态
    assert!(is_rumble_stop(&bt_output(0x00, 0x00, 0x00)));
}

#[test]
fn truncated_or_foreign_reports_carry_no_rumble_information() {
    // 参考实现的截断门槛:len < base+32 一律无信息(不 panic、不猜测)
    assert_eq!(parse_rumble(&usb_output(0x01, 0, 0x40, 0x40)[..32]), None);
    assert!(!is_rumble_stop(&usb_output(0x00, 0x00, 0, 0)[..4]));

    // 非 USB/BT 输出报文 id(如输入报文 0x01)不参与任何判定
    assert_eq!(parse_rumble(&[0x01u8; 64]), None);
    assert!(!is_rumble_stop(&[0x01u8; 64]));
    assert_eq!(parse_rumble(&[]), None);
    assert!(!is_rumble_stop(&[]));
}
