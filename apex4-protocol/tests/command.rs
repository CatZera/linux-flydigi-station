//! 协议编解码接缝——vendor 命令通道 05 系帧与 236 设备信息应答的金样本测试。
//!
//! 事实来源:flydigi-apex4-linux `docs/PROTOCOL.md` "Command channel" 章节、
//! `apex4ds5/legacy.py`(参考实现)与笔记 02;样例逐字节转抄,不得改写。

use apex4_protocol::command::{
    CMD_GET_DEVICE_INFO, CMD_REPORT_ID, COMMAND_FRAME_LEN, ECHO_OFFSET, encode_command_frame,
};

/// 参考实现 `read_device_info` 实际发出的帧(legacy.py L142):
/// `bytes([CMD_REPORT_ID, CMD_GET_DEVICE_INFO] + [0]*10)` = 12 字节。
#[test]
fn device_info_command_is_05_ec_zero_padded_to_12_bytes() {
    let frame = encode_command_frame(CMD_GET_DEVICE_INFO, &[]);
    assert_eq!(
        frame,
        [
            0x05, 0xec, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0 //
        ]
    );
}

/// 帧长恒为 12(PROTOCOL.md:Out: 12 bytes, `[0x05, cmd, args...]`);
/// 参数不足的尾部零填充,超出容量的参数是调用方协议错误。
#[test]
fn args_are_zero_padded_and_frame_length_is_always_12() {
    // 震动命令 `05 0F <L> <R>`(legacy.py L155–L157)按 12 字节帧发出:
    // 4 字节短写在部分方言下会被静默忽略(mac protocol.md:5 字节报告被忽略),
    // 统一走 12 字节零填充形式。
    let frame = encode_command_frame(0x0f, &[0x80, 0xff]);
    assert_eq!(frame.len(), COMMAND_FRAME_LEN);
    assert_eq!(frame, [0x05, 0x0f, 0x80, 0xff, 0, 0, 0, 0, 0, 0, 0, 0]);
}

/// 照抄守卫:协议常量与参考实现逐字一致(legacy.py L40–L45)。
#[test]
fn constants_match_reference_verbatim() {
    assert_eq!(CMD_REPORT_ID, 0x05);
    assert_eq!(CMD_GET_DEVICE_INFO, 236);
    assert_eq!(COMMAND_FRAME_LEN, 12);
    assert_eq!(ECHO_OFFSET, 15);
}
