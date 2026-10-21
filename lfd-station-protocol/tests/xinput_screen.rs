//! XInput 屏幕上传帧编解码接缝——A5 D0/D1/D2/D3 出帧金样本与 5A A5
//! 应答解析的金样本测试。
//!
//! 事实来源:mac 项目 `docs/protocol.md` §2(XInput framing:15 字节命令帧
//! `A5 <cmd> <args…> <crc>`、应答住在 64 字节输入报文偏移 14 起的 vendor
//! payload)与 §6(Screen upload,逐字)。金样例的字节照文档布局手写,
//! CRC 手算写进注释,不得改写文档字节。

use lfd_station_protocol::xinput_screen::{
    DATA_CHUNK_LEN, GIF_TYPE_GIF, PERIOD_SS34, SCREEN_CMD_DATA, SCREEN_CMD_END,
    SCREEN_CMD_END_ALL, SCREEN_CMD_START, SCREEN_DATA_FRAME_LEN, XINPUT_COMMAND_FRAME_LEN,
    encode_screen_data, encode_screen_end, encode_screen_end_all, encode_screen_start,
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

use lfd_station_protocol::xinput_screen::encode_xinput_command;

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
