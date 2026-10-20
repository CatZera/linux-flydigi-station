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

use apex4_protocol::dualsense::parse_rumble;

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

#[test]
fn usb_output_report_with_motor_flag_parses_rumble_levels() {
    // 内核 hid-playstation 发 rumble 的典型形态:flag0 MOTOR=0x01。
    // 马达字节顺序是易错点:右马达在 base+2、左马达在 base+3,
    // 返回 (左, 右) ——与物理手柄 05 0F <L> <R> 的参数序一致。
    let rumble = parse_rumble(&usb_output(0x01, 0, 0xC8, 0x64)).expect("MOTOR 位置位即有效");
    assert_eq!(rumble, (0x64, 0xC8), "返回 (左, 右)");
}
