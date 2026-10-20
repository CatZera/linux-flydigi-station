//! 协议编解码接缝——vendor 命令通道 05 系帧与 236 设备信息应答的金样本测试。
//!
//! 事实来源:flydigi-apex4-linux `docs/PROTOCOL.md` "Command channel" 章节、
//! `apex4ds5/legacy.py`(参考实现)与笔记 02;样例逐字节转抄,不得改写。

use apex4_protocol::command::{
    CMD_GET_DEVICE_INFO, CMD_REPORT_ID, COMMAND_FRAME_LEN, ECHO_OFFSET, command_echo,
    encode_command_frame, is_known_echo,
};

/// PROTOCOL.md 附录逐字转抄的一条真实 236 应答(底座连接,截断处补零
/// 到输入帧最小长度 32;解析只用到 byte 15,补零不影响)。
const REAL_REPLY_236: [u8; 32] = [
    0x04, 0xff, 0xf0, 0x54, 0x00, 0x07, 0xce, 0x96, 0x54, 0x35, 0x68, 0x04, 0x02, 0x00, 0x02, 0xec,
    0x00, 0x00, 0xe3, 0x00, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
];

/// 普通输入状态帧(`04 FE …`,按 mac protocol.md §9 帧型区分构造;
/// byte 15 处放一个不在回显集合里的值)。
const PLAIN_INPUT_FRAME: [u8; 32] = [
    0x04, 0xfe, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x1a,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
];

/// 应答不是独立 report:它混在 0x04 输入流里,唯一标识是 byte 15 的
/// 命令回显。等独立应答 report 会永远等不到(PROTOCOL.md L134–L136)。
#[test]
fn reply_is_recognized_by_command_echo_in_byte_15() {
    assert_eq!(command_echo(&REAL_REPLY_236), Some(236));
    // byte 15 不在回显集合里的普通输入帧:不是应答
    assert_eq!(command_echo(&PLAIN_INPUT_FRAME), None);
}

/// 短帧、非 04 前缀帧一概不是输入流帧(参考实现 is_input 判据)。
#[test]
fn short_or_non_input_frames_are_never_replies() {
    assert_eq!(command_echo(&REAL_REPLY_236[..31]), None);
    assert_eq!(command_echo(&[]), None);
    let mut not_input = REAL_REPLY_236;
    not_input[0] = 0x05;
    assert_eq!(command_echo(&not_input), None);
}

/// 照抄守卫:已知回显集合与参考实现 command_echo 逐字一致
/// (legacy.py L169:`(236, 235, 234, 231, 229, 51, 17)`)。
#[test]
fn known_echo_set_matches_reference_verbatim() {
    for cmd in [236u8, 235, 234, 231, 229, 51, 17] {
        assert!(is_known_echo(cmd), "{cmd} 必须在回显集合里");
    }
    assert!(
        !is_known_echo(0x0f),
        "震动命令 0x0F 不在集合里(参考实现如此)"
    );
    assert!(!is_known_echo(0));
}

/// byte 15 恰好落进回显集合的输入帧会被当作应答——这是协议固有的
/// 歧义(参考实现同样接受),回显判别以集合为准,不做二次校验。
#[test]
fn plain_frame_with_coincident_byte15_is_treated_as_reply() {
    let mut coincident = PLAIN_INPUT_FRAME;
    coincident[ECHO_OFFSET] = 236;
    assert_eq!(command_echo(&coincident), Some(236));
}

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
