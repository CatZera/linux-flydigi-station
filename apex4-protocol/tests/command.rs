//! 协议编解码接缝——vendor 命令通道 05 系帧与 236 设备信息应答的金样本测试。
//!
//! 事实来源:flydigi-apex4-linux `docs/PROTOCOL.md` "Command channel" 章节、
//! `apex4ds5/legacy.py`(参考实现)与笔记 02;样例逐字节转抄,不得改写。

use apex4_protocol::command::{
    BATTERY_CHARGING, BATTERY_MAX_LEVEL, CMD_GET_DEVICE_INFO, CMD_REPORT_ID, COMMAND_FRAME_LEN,
    DEVICE_TYPE_APEX4, ECHO_OFFSET, command_echo, encode_command_frame, is_known_echo,
    parse_device_info,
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

/// 金样本:PROTOCOL.md 附录逐字注解的真实 236 应答,全部字段按表解码。
///
/// ```text
/// 04 ff f0 54 00 07 ce 96 54 35 68 04 02 00 02 ec
///       ^^ ^^    ^^^^^^^^^^^ ^^ ^^ ^^ ^^ ^^ ^^ ^^
///       |  |     MAC         fw    |  |  |  |  echo 0xEC
///       |  DeviceType 84      |    |  |  |  motion 2
///       |                     |    |  |  connection 0 = dongle
///       |                     |    |  CPU 2 = wch ch573
///       |                     |    battery 4 of 5
/// ```
#[test]
fn parses_every_field_of_the_recorded_reply() {
    let info = parse_device_info(&REAL_REPLY_236).expect("金样本应答必须解析成功");

    assert_eq!(info.device_type, 84);
    assert_eq!(info.mac, [0x07, 0xce, 0x96, 0x54]);
    assert_eq!(info.firmware, [0x35, 0x68]);
    assert_eq!(info.battery_level, 4);
    assert_eq!(info.cpu_type, 2);
    assert_eq!(info.connection, 0);
    assert_eq!(info.motion_sensor_type, 2);
}

/// 固件两字节按 nibble 展开为 H2.H1.L2.L1,先读 byte 10 再读 byte 9
/// (参考实现返回 `(data[10], data[9])`;版本格式出处 SS4 分析 §6)。
/// 样例 bytes 9,10 = 35 68 → 6.8.3.5(与 SS4 实测的 6.8.3.x 系列吻合)。
#[test]
fn firmware_decodes_as_nibbles_high_byte_first() {
    let info = parse_device_info(&REAL_REPLY_236).unwrap();
    assert_eq!(info.firmware_version(), "6.8.3.5");
}

/// 电量是等级不是百分比:0..5 共 5 级,6 是"充电中"哨兵。
/// 当百分比读会得到"4% 挂一整晚"而手柄屏显几乎满电
/// (PROTOCOL.md L157–L159,flydigictl issue #5 的根因)。
#[test]
fn battery_is_a_level_with_charging_sentinel() {
    let info = parse_device_info(&REAL_REPLY_236).unwrap();
    assert_eq!(info.battery_level, 4);
    assert!(!info.battery_charging());

    let mut charging = REAL_REPLY_236;
    charging[11] = BATTERY_CHARGING;
    let info = parse_device_info(&charging).unwrap();
    assert!(info.battery_charging());
    assert_eq!(info.battery_level, 6, "充电哨兵原样保留,不换算");
}

/// 回显不是 236 的帧不是设备信息应答;短帧一概拒绝。
#[test]
fn non_device_info_frames_are_rejected() {
    assert_eq!(parse_device_info(&PLAIN_INPUT_FRAME), None);
    assert_eq!(parse_device_info(&REAL_REPLY_236[..31]), None);
    assert_eq!(parse_device_info(&[]), None);
}

/// 照抄守卫:语义常量与参考实现逐字一致(legacy.py L40–L45、L176–L177)。
#[test]
fn semantic_constants_match_reference_verbatim() {
    assert_eq!(DEVICE_TYPE_APEX4, 84);
    assert_eq!(BATTERY_MAX_LEVEL, 5);
    assert_eq!(BATTERY_CHARGING, 6);
}

/// 连接类型语义(有线=1、底座=0)来自"一根 USB 线推翻邻字节"的实测
/// (PROTOCOL.md L161–L164):byte 13 在插线后变 1,byte 14 恒为 2。
#[test]
fn connection_byte_semantics_survive_a_cable() {
    let mut wired = REAL_REPLY_236;
    wired[13] = 1; // 插上 USB 线后唯一变化的字节
    let info = parse_device_info(&wired).unwrap();
    assert_eq!(info.connection, 1);
    assert_eq!(info.motion_sensor_type, 2, "byte 14 不随连接方式变化");
}
