//! 协议编解码接缝——vendor 命令通道 05 系帧与 236 设备信息应答的金样本测试。
//!
//! 事实来源:flydigi-apex4-linux `docs/PROTOCOL.md` "Command channel" 章节、
//! `lfd-stationds5/legacy.py`(参考实现)与笔记 02;样例逐字节转抄,不得改写。

use lfd_station_protocol::command::{
    BATTERY_CHARGING, BATTERY_MAX_LEVEL, CMD_GET_DEVICE_INFO, CMD_HAPTIC, CMD_REPORT_ID,
    CMD_SLEEP_TIME, COMMAND_FRAME_LEN, DEVICE_TYPE_APEX4, ECHO_OFFSET, SLEEP_SUB_GET,
    SLEEP_SUB_SET, command_echo, encode_command_frame, is_known_echo, is_payload_echo,
    parse_device_info, parse_sleep_time,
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

// ---------------------------------------------------------------------------
// F2 睡眠时间族(工单 09)。事实来源:笔记 02 §6 与笔记 08 #9——同一对
// 子命令在材料里至少三种用法,sleep 方向(读 `05 F2 03`、写 `05 F2 02 <t>`)
// 有两处独立出处且一处标 "set verified",按笔记实现建议作为默认;
// status bar 用法不在本工单范围。
// ---------------------------------------------------------------------------

/// mac 项目实测的 `05 F2 03` 应答 payload:`f2 03 0f ff`
/// (space-station-mac protocol.md §11 L318–L319)。payload 从帧偏移 3 起:
/// `r[3]=242`(命令族回显)、`r[4]=3`(子命令回显,protocol.md §3 L54
/// "r[3]=242, r[4]=3/4")、`r[5]=0x0f`=15(与 GUI 观测的睡眠时间 15 吻合,
/// §3 L60 "r[17] observed 15")。
///
/// bytes 0–2(04 ff f0)按 236 应答样本的形态构造——F2 应答的这三个字节
/// 材料未记录,解码不依赖它们;byte 15 置 0:它**必须**不在回显集合里,
/// 正是 F2 族无法走 byte-15 应答对齐的原因。
const REAL_REPLY_F2_GET: [u8; 32] = [
    0x04, 0xff, 0xf0, 0xf2, 0x03, 0x0f, 0xff, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0,
];

/// 金样本:payload 回显在偏移 3(`f2 03`),睡眠时间值在 byte 5(=15)。
/// byte 5 的取值位置是**由观测样本推导**(材料只给了 payload 四字节与
/// GUI 观测值 15 的对应),实机待验(见 docs/verified.md)。
#[test]
fn sleep_time_reply_decodes_value_at_byte_5() {
    assert_eq!(parse_sleep_time(&REAL_REPLY_F2_GET), Some(15));
}

/// F2 族应答不走 byte-15 回显:0xF2 不在参考实现的回显集合里
/// (legacy.py L169),金样本 byte 15 = 0 也不会被 [`command_echo`] 认出。
/// 这就是传输层需要 payload 回显对齐路径的原因(参考实现对 `05 0F`
/// 也当作无应答的 fire-and-forget)。
#[test]
fn f2_family_is_not_identifiable_via_byte15_echo() {
    assert!(!is_known_echo(CMD_SLEEP_TIME));
    assert_eq!(command_echo(&REAL_REPLY_F2_GET), None);
}

/// payload 回显判别:输入流帧且偏移 3 起与给定前缀逐字节相等才算。
#[test]
fn payload_echo_matches_prefix_at_offset_3() {
    assert!(is_payload_echo(
        &REAL_REPLY_F2_GET,
        &[CMD_SLEEP_TIME, SLEEP_SUB_GET]
    ));
    // 子命令不同(set 的应答形状 r[4]=4)不算 get 的应答
    assert!(!is_payload_echo(
        &REAL_REPLY_F2_GET,
        &[CMD_SLEEP_TIME, SLEEP_SUB_SET]
    ));
    // 普通输入帧、短帧、非 04 前缀帧一概不是
    assert!(!is_payload_echo(
        &PLAIN_INPUT_FRAME,
        &[CMD_SLEEP_TIME, SLEEP_SUB_GET]
    ));
    assert!(!is_payload_echo(
        &REAL_REPLY_F2_GET[..31],
        &[CMD_SLEEP_TIME, SLEEP_SUB_GET]
    ));
    let mut not_input = REAL_REPLY_F2_GET;
    not_input[0] = 0x05;
    assert!(!is_payload_echo(
        &not_input,
        &[CMD_SLEEP_TIME, SLEEP_SUB_GET]
    ));
    // 前缀比帧还长:不可能匹配
    assert!(!is_payload_echo(
        &REAL_REPLY_F2_GET,
        &[0xf2, 0x03, 0x0f, 0xff, 0x00, 0x11]
    ));
}

/// 非睡眠时间 get 应答的帧一概解码失败:普通输入帧、set 形状、短帧。
#[test]
fn non_sleep_time_frames_are_rejected() {
    assert_eq!(parse_sleep_time(&PLAIN_INPUT_FRAME), None);
    assert_eq!(parse_sleep_time(&REAL_REPLY_F2_GET[..31]), None);
    assert_eq!(parse_sleep_time(&[]), None);
    // r[4] 是 set 子命令回显,不是 get 应答
    let mut set_shaped = REAL_REPLY_F2_GET;
    set_shaped[4] = SLEEP_SUB_SET;
    assert_eq!(parse_sleep_time(&set_shaped), None);
}

/// 照抄守卫:命令常量与来源逐字一致——`CMD_HAPTIC=0x0F`(legacy.py
/// L40–L45)、F2=242 且 sleep 读 03 / 写 02(mac protocol.md §3 L54 标
/// "set verified"、SS4 分析 §4.2 L138,双源同向)。
#[test]
fn haptic_and_sleep_constants_match_sources_verbatim() {
    assert_eq!(CMD_HAPTIC, 0x0f);
    assert_eq!(CMD_SLEEP_TIME, 242);
    assert_eq!(SLEEP_SUB_GET, 0x03);
    assert_eq!(SLEEP_SUB_SET, 0x02);
}

/// sleep 族命令帧按文档形态编码:读 `05 F2 03`、写 `05 F2 02 <t>`,
/// 均零填充至 12 字节。
#[test]
fn sleep_frames_encode_as_documented() {
    assert_eq!(
        encode_command_frame(CMD_SLEEP_TIME, &[SLEEP_SUB_GET]),
        [0x05, 0xf2, 0x03, 0, 0, 0, 0, 0, 0, 0, 0, 0]
    );
    assert_eq!(
        encode_command_frame(CMD_SLEEP_TIME, &[SLEEP_SUB_SET, 15]),
        [0x05, 0xf2, 0x02, 0x0f, 0, 0, 0, 0, 0, 0, 0, 0]
    );
}

// ---------------------------------------------------------------------------
// flash 操作族(工单 12):`05 50 02 <cfgId>` 查随机 id → payload
// `[80, 2, hi, lo, cfg]` 在 r[3..](笔记 06 §4、MP L52);保存命令
// `05 50 03 <hi> <lo>` 用 id = 随机 id + 1。
// ---------------------------------------------------------------------------

use lfd_station_protocol::command::{
    CMD_FLASH, FLASH_SUB_RANDOM_ID, FLASH_SUB_SAVE, parse_random_id,
};

/// 随机 id 应答:payload 回显 `50 02` 在偏移 3,hi/lo 在 r[5]/r[6],
/// 槽号回显在 r[7](样本布局照笔记 06 §4 的 payload 形态手写)。
#[test]
fn random_id_reply_decodes_hi_lo_bytes() {
    let mut reply = [0u8; 32];
    reply[0] = 0x04;
    reply[3] = 0x50;
    reply[4] = 0x02;
    reply[5] = 0xab;
    reply[6] = 0xcd;
    reply[7] = 0x00; // cfgId 回显
    assert_eq!(parse_random_id(&reply), Some((0xab, 0xcd)));

    // 子命令不对(save 的应答)不是随机 id 应答
    reply[4] = FLASH_SUB_SAVE;
    assert_eq!(parse_random_id(&reply), None);
    // 普通输入帧 / 短帧
    assert_eq!(parse_random_id(&PLAIN_INPUT_FRAME), None);
    assert_eq!(parse_random_id(&reply[..31]), None);
}

/// 照抄守卫:flash 族常量与笔记 06 §4 逐字一致(05 50 02 随机 id、
/// 05 50 03 保存到 flash)。
#[test]
fn flash_family_constants_match_sources_verbatim() {
    assert_eq!(CMD_FLASH, 0x50);
    assert_eq!(FLASH_SUB_RANDOM_ID, 0x02);
    assert_eq!(FLASH_SUB_SAVE, 0x03);
}

// ---------------------------------------------------------------------------
// 写应答族判据(归一):一条命令帧是否期待写族 ack——分块写序列帧
// (start 05 EA/05 E7 零尾、data byte 12 = A0)按族等,其余按字面回显等。
// 传输层的应答等待与出帧校验共用这一条判据。
// ---------------------------------------------------------------------------

use lfd_station_protocol::blob::encode_config_write_start;
use lfd_station_protocol::command::expects_write_ack;
use lfd_station_protocol::led::{encode_led_parcel, encode_led_write_start};

#[test]
fn chunked_write_frames_expect_a_write_family_ack() {
    // 两个 start(config 05 EA、LED 05 E7)与 data parcel(05 33,A0 标记)
    let config_start = encode_config_write_start(79, 0);
    let led_start = encode_led_write_start(0, 50);
    let data = encode_led_parcel(4, &[0u8; 10]);
    for frame in [&config_start[..], &led_start[..], &data[..]] {
        assert!(expects_write_ack(frame), "{frame:02x?} 必须按写族等 ack");
    }

    // 12 字节短命令(读/信息/flash 族)按字面回显等
    assert!(!expects_write_ack(&encode_command_frame(235, &[0])));
    assert!(!expects_write_ack(&encode_command_frame(
        0x50,
        &[0x02, 0x00]
    )));

    // 零尾 + 非写族命令不是任何合法形态:data parcel 的 A0 被清零后
    // 既不是 data 帧,也不是 start(命令字节是数据命令 33)
    let mut broken = data;
    broken[12] = 0;
    assert!(!expects_write_ack(&broken), "零尾只属于 EA/E7 start");
}

/// 切换 USB 模式命令(`05 ED`,237):DInput → XInput,发后设备重枚举为
/// 045e:028e(mac protocol.md §1 "Software mode switch",2026-09-04 真机
/// 验证)。0xED 不在回显集合里(设备直接消失重枚举),发送侧 fire-and-forget。
#[test]
fn switch_mode_command_is_05_ed() {
    let frame = encode_command_frame(lfd_station_protocol::command::CMD_SWITCH_MODE, &[]);
    assert_eq!(
        frame,
        [
            0x05, 0xed, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0 //
        ]
    );
    // 命令字节照文档逐字:237 = 0xED
    assert_eq!(lfd_station_protocol::command::CMD_SWITCH_MODE, 237);
}

#[test]
fn parse_module_versions_decodes_observed_hardware_values() {
    use lfd_station_protocol::command::{
        CMD_MODULE_VERSIONS, MODULE_VERSIONS_SUB, ModuleVersions, parse_module_versions,
    };

    let raw = [0x03, 0x09, 0x01, 0x13, 0x04, 0x01, 0x80, 0x80, 0x00, 0x00];
    let mut reply = [0u8; 32];
    reply[0] = 0x04;
    reply[3] = CMD_MODULE_VERSIONS;
    reply[4] = MODULE_VERSIONS_SUB;
    reply[5..15].copy_from_slice(&raw);

    assert_eq!(
        parse_module_versions(&reply),
        Some(ModuleVersions {
            trigger: Some("0.3.0.9".to_string()),
            screen: Some("0.1.1.3".to_string()),
            switch: Some("0.4.0.1".to_string()),
            adc: Some("0.128.8.0".to_string()),
            nearlink: None,
            raw,
        })
    );
}

#[test]
fn parse_module_versions_returns_none_on_wrong_echo_or_short_frame() {
    use lfd_station_protocol::command::{
        CMD_MODULE_VERSIONS, MODULE_VERSIONS_SUB, parse_module_versions,
    };

    let mut reply = [0u8; 32];
    reply[0] = 0x04;
    reply[3] = CMD_MODULE_VERSIONS;
    reply[4] = MODULE_VERSIONS_SUB;

    // 短帧
    assert_eq!(parse_module_versions(&reply[..31]), None);
    // 非 0x04 报告
    let mut non_input = reply;
    non_input[0] = 0x05;
    assert_eq!(parse_module_versions(&non_input), None);
    // 错误子命令回显
    let mut wrong_sub = reply;
    wrong_sub[4] = 0x02;
    assert_eq!(parse_module_versions(&wrong_sub), None);
    // 错误命令族回显
    let mut wrong_cmd = reply;
    wrong_cmd[3] = 0xf2;
    assert_eq!(parse_module_versions(&wrong_cmd), None);
}

#[test]
fn encode_adc_calibration_frames_match_protocol() {
    use lfd_station_protocol::command::encode_adc_calibration;

    assert_eq!(
        encode_adc_calibration(true),
        [0x05, 0xe2, 0x01, 0, 0, 0, 0, 0, 0, 0, 0, 0]
    );
    assert_eq!(
        encode_adc_calibration(false),
        [0x05, 0xe2, 0x02, 0, 0, 0, 0, 0, 0, 0, 0, 0]
    );
}
