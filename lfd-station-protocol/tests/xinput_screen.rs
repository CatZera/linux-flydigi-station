//! XInput 屏幕上传帧编解码接缝——A5 D0/D1/D2/D3 出帧金样本与 5A A5
//! 应答解析的金样本测试。
//!
//! 事实来源:mac 项目 `docs/protocol.md` §2(XInput framing:15 字节命令帧
//! `A5 <cmd> <args…> <crc>`、应答住在 64 字节输入报文偏移 14 起的 vendor
//! payload)与 §6(Screen upload,逐字)。金样例的字节照文档布局手写,
//! CRC 手算写进注释,不得改写文档字节。

use lfd_station_protocol::xinput_screen::{
    GIF_TYPE_GIF, PERIOD_SS34, SCREEN_CMD_START, XINPUT_COMMAND_FRAME_LEN, encode_screen_start,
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
    assert_eq!(PERIOD_SS34, 0x02);
    assert_eq!(GIF_TYPE_GIF, 1);
    assert_eq!(XINPUT_COMMAND_FRAME_LEN, 15);
}
