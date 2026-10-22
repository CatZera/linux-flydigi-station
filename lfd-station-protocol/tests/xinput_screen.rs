//! XInput 屏幕上传帧编解码接缝——A5 D0/D1/D2/D3 出帧金样本与 5A A5
//! 应答解析的金样本测试。
//!
//! 事实来源:mac 项目 `docs/protocol.md` §2(XInput framing:15 字节命令帧
//! `A5 <cmd> <args…> <crc>`、应答住在 64 字节输入报文偏移 14 起的 vendor
//! payload)与 §6(Screen upload,逐字)。金样例的字节照文档布局手写,
//! CRC 手算写进注释,不得改写文档字节。

use lfd_station_protocol::xinput_screen::{
    DATA_CHUNK_LEN, GIF_TYPE_GIF, PERIOD_SS34, SCREEN_CMD_DATA, SCREEN_CMD_END, SCREEN_CMD_END_ALL,
    SCREEN_CMD_START, SCREEN_DATA_FRAME_LEN, XINPUT_COMMAND_FRAME_LEN, encode_screen_data,
    encode_screen_end, encode_screen_end_all, encode_screen_start,
};

/// start 帧金样本(gifType=1、N=35、num=1、period=02、size=25 604)。
/// 布局照 §6:
/// `A5 D0 09 01 <gifType> <N> <num> <period> <sizeHi> <sizeLo> <crc> 00 00 00 00`
/// (25 604 = 0x6404,帧大小 = 4 字节 LVGL 头 + 160×80 RGB565)。
/// CRC 手算(sum(bytes 1..9),即不含 A5、不含零尾):
/// D0+09+01+01+23+01+02+64+04 = 361 → &0xFF = 0x69
#[test]
fn start_frame_encodes_as_documented() {
    let frame = encode_screen_start(GIF_TYPE_GIF, 35, 1, 25_604);
    assert_eq!(frame.len(), XINPUT_COMMAND_FRAME_LEN);
    assert_eq!(
        frame,
        [
            0xA5, 0xD0, 0x09, 0x01, 0x01, 0x23, 0x01, 0x02, 0x64, 0x04, 0x69, 0x00, 0x00, 0x00,
            0x00,
        ]
    );
}

/// 照抄守卫:命令字节与 period 常量与文档逐字一致(§6:D0..D3、
/// period 照 Space Station 3.4 硬编码 02)。
#[test]
fn screen_constants_match_sources_verbatim() {
    assert_eq!(SCREEN_CMD_START, 0xD0);
    assert_eq!(SCREEN_CMD_DATA, 0xD1);
    assert_eq!(SCREEN_CMD_END, 0xD2);
    assert_eq!(SCREEN_CMD_END_ALL, 0xD3);
    assert_eq!(PERIOD_SS34, 0x02);
    assert_eq!(GIF_TYPE_GIF, 1);
    assert_eq!(XINPUT_COMMAND_FRAME_LEN, 15);
    assert_eq!(SCREEN_DATA_FRAME_LEN, 31);
    assert_eq!(DATA_CHUNK_LEN, 26);
}

/// data 帧金样本(满 26 字节块,offset 0):块内容 = LVGL 帧头
/// `04 80 02 0A`(§6 金样本)+ 22 字节零像素——正是上传第一包的样子。
/// 布局照 §6:`A5 D1 <offHi> <offLo> <26 data bytes, FF-padded> <crc>`。
/// CRC 手算(sum(bytes 1..29)):
/// D1 + 00 + 00 + (04+80+02+0A) + 22×00 = 209+144 = 353 → &0xFF = 0x61
#[test]
fn data_frame_encodes_full_chunk_as_documented() {
    let mut chunk = [0u8; DATA_CHUNK_LEN];
    chunk[..4].copy_from_slice(&[0x04, 0x80, 0x02, 0x0A]);
    let frame = encode_screen_data(0, &chunk);
    assert_eq!(frame.len(), SCREEN_DATA_FRAME_LEN);
    // 头 4 字节:A5 + cmd + offset(0,大端两字节)
    assert_eq!(frame[..4], [0xA5, 0xD1, 0x00, 0x00][..]);
    // 26 字节数据:LVGL 帧头 + 22 字节零像素
    assert_eq!(frame[4..8], [0x04, 0x80, 0x02, 0x0A][..]);
    assert_eq!(frame[8..30], [0x00; 22][..]);
    // CRC = 0x61(手算见上)
    assert_eq!(frame[30], 0x61);
}

/// data 帧金样本(短块 FF 填充,offset 0x1234):一帧的最后一包只有
/// 20 字节真数据(25 604 = 984×26 + 20),余下以 FF 填充——非零填充
/// 字节必须参与 CRC。样例取 1 字节真数据 + 25 字节 FF:
/// CRC 手算(sum(bytes 1..29)):
/// D1 + 12 + 34 + AB + 25×FF = 209+18+52+171+6375 = 6825 → &0xFF = 0xA9
#[test]
fn data_frame_pads_short_chunk_with_ff_into_crc() {
    let frame = encode_screen_data(0x1234, &[0xAB]);
    // 头 5 字节:A5 + cmd + offset 0x1234(大端:12 在前)+ 1 字节数据
    assert_eq!(frame[..5], [0xA5, 0xD1, 0x12, 0x34, 0xAB][..]);
    // 余下 25 字节全部 FF 填充(不是零),且参与 CRC
    assert_eq!(frame[5..30], [0xFF; 25][..]);
    // CRC = 0xA9(手算见上)
    assert_eq!(frame[30], 0xA9);
}

/// end 帧金样本(num=1、sent=25 604,即整帧 985 包全部送达)。
/// 布局照 §6:`A5 D2 07 01 <num> <sentHi> <sentLo> 00 <crc> 00…`(15 B)。
/// CRC 手算(sum(bytes 1..7)):
/// D2+07+01+01+64+04+00 = 323 → &0xFF = 0x43
#[test]
fn end_frame_encodes_as_documented() {
    let frame = encode_screen_end(1, 25_604);
    assert_eq!(frame.len(), XINPUT_COMMAND_FRAME_LEN);
    assert_eq!(
        frame,
        [
            0xA5, 0xD2, 0x07, 0x01, 0x01, 0x64, 0x04, 0x00, 0x43, // 头 9 字节含 crc
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, // 零尾 6 字节
        ]
    );
}

/// EndAll 帧金样本(N=35,全部帧上传完毕)。
/// 布局照 §6:`A5 D3 07 01 <N> 00 00 00 <crc> …`(15 B)——与 end 帧
/// 同形态,num 换成总帧数、sent 清零。
/// CRC 手算(sum(bytes 1..7)):D3+07+01+23+00+00+00 = 254 = 0xFE
///
/// 固件以 **D2** 应答 EndAll(不是 D3,§6 已知 quirk)——那是应答侧
/// 的事,出帧照 D3(见下方应答解析测试)。
#[test]
fn end_all_frame_encodes_as_documented() {
    let frame = encode_screen_end_all(35);
    assert_eq!(frame.len(), XINPUT_COMMAND_FRAME_LEN);
    assert_eq!(
        frame,
        [
            0xA5, 0xD3, 0x07, 0x01, 0x23, 0x00, 0x00, 0x00, 0xFE, // 头 9 字节含 crc
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, // 零尾 6 字节
        ]
    );
}

// ---------------------------------------------------------------------------
// 通用 XInput 15B 命令帧(§2):`A5 <cmd> <args…> <crc>`,crc = bytes
// [0..13] 之和 &0xFF(**含 A5**,与屏幕帧不含 A5 的中段 crc 不同)。
// 屏幕上传流程自身不用它,但收尾的"切回 DInput"(`A5 17`,§1 verified)
// 走这一形态,编排工单直接复用本入口。
// ---------------------------------------------------------------------------

use lfd_station_protocol::xinput_screen::{CMD_SWITCH_TO_DINPUT, encode_xinput_command};

/// 金样本:`A5 17`(cmd 23,XInput → DInput,§1 verified 2026-09-04)。
/// crc 手算(sum(bytes[0..13]) = A5 + 17 + 12×00):165+23 = 188 = 0xBC
#[test]
fn generic_xinput_command_encodes_a5_17_switch_frame() {
    let frame = encode_xinput_command(0x17, &[]);
    assert_eq!(frame.len(), XINPUT_COMMAND_FRAME_LEN);
    assert_eq!(
        frame,
        [
            0xA5, 0x17, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, // 零填充 args
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, //
            0xBC, // crc = sum(bytes[0..13])
        ]
    );
}

/// 带参形态:args 零填充到 14 字节,crc 盖住前 13 字节(含 A5 与 cmd)。
/// 样例 `A5 12 80 FF`(震动,§3):crc = A5+12+80+FF+10×00 = 165+18+128+255
/// = 566 → &0xFF = 0x36
#[test]
fn generic_xinput_command_pads_args_and_covers_header_in_crc() {
    let frame = encode_xinput_command(0x12, &[0x80, 0xFF]);
    assert_eq!(frame[..4], [0xA5, 0x12, 0x80, 0xFF][..]);
    assert_eq!(frame[4..14], [0x00; 10][..]);
    assert_eq!(frame[14], 0x36);
}

// ---------------------------------------------------------------------------
// 应答解析(§2/§6):应答不是独立 report,它混在 64 字节 Xbox 输入报文
// 里,vendor payload 从偏移 14 起;`r[14]==0x5A && r[15]==0xA5` 才是
// screen 应答,cmd=r[16]、ret=r[18](0=ok,1=resend)、size/offset=
// r[19..20] 大端。§6 未记录完整真实样本,金样例按文档字段偏移构造,
// 字节字面量手写。
// ---------------------------------------------------------------------------

use lfd_station_protocol::xinput_screen::{RET_OK, RET_RESEND, ScreenReply, parse_screen_reply};

/// 构造一条 64 字节输入报文,r[16]/r[18]/r[19..20] 按文档偏移填入。
fn screen_reply_report(cmd: u8, ret: u8, value: [u8; 2]) -> [u8; 64] {
    let mut report = [0u8; 64];
    report[14] = 0x5A;
    report[15] = 0xA5;
    report[16] = cmd;
    report[18] = ret;
    report[19] = value[0];
    report[20] = value[1];
    report
}

/// D1 应答 ret=0(ok):下一包 offset 在 r[19..20] 大端。第一包(26 字节)
/// 送达后固件回 26(0x00 1A)。
#[test]
fn data_reply_ok_decodes_next_offset_big_endian() {
    let reply = parse_screen_reply(&screen_reply_report(SCREEN_CMD_DATA, RET_OK, [0x00, 0x1A]))
        .expect("D1 ok 应答应解析");
    assert_eq!(
        reply,
        ScreenReply {
            cmd: SCREEN_CMD_DATA,
            ret: RET_OK,
            size_or_offset: 26,
        }
    );
    assert!(!reply.wants_resend());
}

/// D1 应答 ret=1(resend):同一包重发,offset 链保持大端——r[19]=0x01、
/// r[20]=0x00 必须解出 256(小端会解出 1,判据即此)。
#[test]
fn data_reply_resend_keeps_big_endian_offset_chain() {
    let reply = parse_screen_reply(&screen_reply_report(
        SCREEN_CMD_DATA,
        RET_RESEND,
        [0x01, 0x00],
    ))
    .expect("D1 resend 应答应解析");
    assert_eq!(reply.ret, RET_RESEND);
    assert_eq!(reply.size_or_offset, 256, "0x0100 大端 = 256,不是 1");
    assert!(reply.wants_resend());
}

/// D0(start)应答:ret=0,r[19..20] 是 size 回显(25 604 = 0x6404 大端)。
#[test]
fn start_reply_echoes_size_big_endian() {
    let reply = parse_screen_reply(&screen_reply_report(SCREEN_CMD_START, RET_OK, [0x64, 0x04]))
        .expect("D0 应答应解析");
    assert_eq!(reply.cmd, SCREEN_CMD_START);
    assert_eq!(reply.size_or_offset, 25_604);
}

/// EndAll 的应答是 **D2**,不是 D3(§6 已知 quirk:固件以 D2 应答
/// EndAll)。解析器必须原样接受 D2——编排层发 D3 后等的就是它。
#[test]
fn end_all_is_acked_as_d2_quirk_and_parser_accepts_it() {
    // 这是发出 A5 D3 后实际会回来的形状:cmd = D2
    let reply = parse_screen_reply(&screen_reply_report(SCREEN_CMD_END, RET_OK, [0x00, 0x00]))
        .expect("EndAll 的 D2 应答必须解析成功(已知 quirk)");
    assert_eq!(reply.cmd, SCREEN_CMD_END);
    assert!(!reply.wants_resend());
}

/// 照抄守卫:ret 语义字节与文档一致(0=ok,1=resend)。
#[test]
fn ret_constants_match_sources_verbatim() {
    assert_eq!(RET_OK, 0);
    assert_eq!(RET_RESEND, 1);
}

// ---------------------------------------------------------------------------
// 拒绝路径:不是 screen 应答的输入一概返回 None,不得 panic。上传期间
// 通道上同时跑着普通命令应答(r[14]==0xA5,无 5A 前缀)与普通输入报文,
// 解析器要把它们让开。
// ---------------------------------------------------------------------------

/// 普通命令应答(r[14]==0xA5、r[15]=cmd,§2)不是 screen 帧:5A 前缀
/// 缺席,必须返回 None。样例是设备信息命令的回显(0x10,§3)。
#[test]
fn plain_command_reply_is_ignored_not_parsed() {
    let mut report = [0u8; 64];
    report[14] = 0xA5;
    report[15] = 0x10; // cmd 回显占住了 A5 的位置——无 5A 前缀
    assert_eq!(parse_screen_reply(&report), None);
}

/// 普通游戏输入报文(r[14] 起*v不是* vendor payload)与 5A 后不跟 A5
/// 的帧都不是 screen 应答。
#[test]
fn plain_input_and_broken_tag_are_ignored() {
    assert_eq!(parse_screen_reply(&[0u8; 64]), None, "全零普通输入报文");
    let mut half_tag = [0u8; 64];
    half_tag[14] = 0x5A;
    half_tag[15] = 0x00; // 5A 后不跟 A5
    assert_eq!(parse_screen_reply(&half_tag), None);
}

/// 短于 r[20] 的缓冲(截断的 URB、空片)一概 None,不 panic。
#[test]
fn short_buffers_are_rejected_without_panic() {
    assert_eq!(parse_screen_reply(&[]), None);
    // 只有标签对、缺 r[19..20]:够不到字段就拒绝
    let mut tag_only = [0u8; 19];
    tag_only[14] = 0x5A;
    tag_only[15] = 0xA5;
    assert_eq!(parse_screen_reply(&tag_only), None);
    assert_eq!(parse_screen_reply(&tag_only[..14]), None);
}

/// 照抄守卫:切回 DInput 的命令字节 `0x17`(cmd 23;mac protocol.md §1,
/// 真机验证 2026-09-04)。帧形态金样本见上方
/// `generic_xinput_command_encodes_a5_17_switch_frame`(逐字同一命令)。
#[test]
fn switch_to_dinput_command_byte_matches_protocol_verbatim() {
    assert_eq!(CMD_SWITCH_TO_DINPUT, 0x17);
}
