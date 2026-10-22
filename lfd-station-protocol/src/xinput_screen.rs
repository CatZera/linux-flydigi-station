//! XInput 通道的 LCD 屏幕上传帧编解码(A5 D0/D1/D2/D3)与应答解析。
//!
//! 事实来源:mac 项目 `docs/protocol.md` §2(XInput framing)与 §6
//! (Screen upload,逐字):
//!
//! - 通用 XInput 命令帧 15 字节 `A5 <cmd> <args…> <crc>`,crc = bytes
//!   `[0..13]` 之和 &0xFF,零填充;
//! - 屏幕上传四命令(§6,start/data/end/EndAll)各有自己的 CRC 位置
//!   (中段、零尾),crc = **不含 A5** 的 args 字节和;
//! - 应答不是独立 report:它混在 64 字节 Xbox 输入报文里,vendor payload
//!   从偏移 14 起;`r[14]==0x5A && r[15]==0xA5` 才是 screen 应答
//!   (§2),cmd=`r[16]`(D0..D3)、ret=`r[18]`(0=ok,1=resend)、
//!   size/offset=`r[19..20]` **大端**;
//! - 固件以 **D2** 应答 EndAll(不是 D3)——已知 quirk,解析器必须接受。
//!
//! 上传只在有线 XInput 通道进行;DInput 版 start(`05 A5 D0 …`)是砖路
//! (进上传模式后固件 NAK 全部 HID OUT,恢复 = 拔电),本模块**没有**
//! DInput 形态的编码入口。

/// 通用 XInput 命令帧总长(§2:"Command packets are 15 bytes")。
pub const XINPUT_COMMAND_FRAME_LEN: usize = 15;

/// start 命令字节(`A5 D0`,§6)。
pub const SCREEN_CMD_START: u8 = 0xD0;

/// data 命令字节(`A5 D1`,§6)。
pub const SCREEN_CMD_DATA: u8 = 0xD1;

/// end 命令字节(`A5 D2`,§6)。
pub const SCREEN_CMD_END: u8 = 0xD2;

/// EndAll 命令字节(`A5 D3`,§6)。固件以 **D2** 应答它(quirk)。
pub const SCREEN_CMD_END_ALL: u8 = 0xD3;

/// §6 记录的 gifType(GIF 上传;单帧壁纸走同一形态)。
pub const GIF_TYPE_GIF: u8 = 1;

/// data 帧总长(§6:31 字节)。
pub const SCREEN_DATA_FRAME_LEN: usize = 31;

/// data 帧每包真数据字节数(§6:26;25 604 字节帧 = 985 包,末包 20 字节)。
pub const DATA_CHUNK_LEN: usize = 26;

/// 帧间隔字节:照 Space Station 3.4 硬编码 02(§6;SS4 语义为 100ms
/// 单位,实测按 3.4 发送)。
pub const PERIOD_SS34: u8 = 0x02;

/// 编码一条 start 帧(§6,总长 15 字节 = 通用命令帧形态):
/// `A5 D0 09 01 <gifType> <N> <num> <period> <sizeHi> <sizeLo> <crc> 00 00 00 00`,
/// crc = sum(bytes 1..9) &0xFF(不含 A5 与零尾),period 固定
/// [`PERIOD_SS34`]。
pub fn encode_screen_start(
    gif_type: u8,
    total_frames: u8,
    frame_num: u8,
    size: u16,
) -> [u8; XINPUT_COMMAND_FRAME_LEN] {
    let mut frame = [0u8; XINPUT_COMMAND_FRAME_LEN];
    frame[0] = 0xA5;
    frame[1] = SCREEN_CMD_START;
    frame[2] = 0x09;
    frame[3] = 0x01;
    frame[4] = gif_type;
    frame[5] = total_frames;
    frame[6] = frame_num;
    frame[7] = PERIOD_SS34;
    frame[8..10].copy_from_slice(&size.to_be_bytes());
    frame[10] = byte_sum(&frame[1..10]);
    frame
}

/// 编码一条 data 帧(§6,总长 31 字节):
/// `A5 D1 <offHi> <offLo> <26 data bytes, FF-padded> <crc = sum(bytes 1..29)>`。
///
/// `chunk` 不足 [`DATA_CHUNK_LEN`] 字节时以 **FF** 填充(不是零),填充
/// 字节参与 CRC;超出时截断(协议帧没有更长形态,调用方协议错误在
/// 传输层校验长度时兜底,同 [`crate::command::encode_command_frame`]
/// 的纪律)。offset 大端两字节。
pub fn encode_screen_data(offset: u16, chunk: &[u8]) -> [u8; SCREEN_DATA_FRAME_LEN] {
    let mut frame = [0xFFu8; SCREEN_DATA_FRAME_LEN];
    frame[0] = 0xA5;
    frame[1] = SCREEN_CMD_DATA;
    frame[2..4].copy_from_slice(&offset.to_be_bytes());
    for (slot, byte) in frame[4..4 + DATA_CHUNK_LEN].iter_mut().zip(chunk) {
        *slot = *byte;
    }
    frame[SCREEN_DATA_FRAME_LEN - 1] = byte_sum(&frame[1..SCREEN_DATA_FRAME_LEN - 1]);
    frame
}

/// 编码一条 end 帧(§6,总长 15 字节):
/// `A5 D2 07 01 <num> <sentHi> <sentLo> 00 <crc> 00…`,
/// crc = sum(bytes 1..7) &0xFF;`sent` 是该帧已送达的字节数(大端)。
pub fn encode_screen_end(frame_num: u8, sent: u16) -> [u8; XINPUT_COMMAND_FRAME_LEN] {
    let mut frame = [0u8; XINPUT_COMMAND_FRAME_LEN];
    frame[0] = 0xA5;
    frame[1] = SCREEN_CMD_END;
    frame[2] = 0x07;
    frame[3] = 0x01;
    frame[4] = frame_num;
    frame[5..7].copy_from_slice(&sent.to_be_bytes());
    // byte 7 保持 00(§6 形态),crc 盖 bytes 1..=7
    frame[8] = byte_sum(&frame[1..8]);
    frame
}

/// 编码一条 EndAll 帧(§6,总长 15 字节):
/// `A5 D3 07 01 <N> 00 00 00 <crc> 00…`——与 end 帧同形态、`sent` 清零;
/// crc = sum(bytes 1..7) &0xFF。
///
/// 固件以 **D2** 应答本命令(不是 D3,§6 已知 quirk);调用方等应答时
/// 按 [`SCREEN_CMD_END`] 对齐,见 [`parse_screen_reply`]。
pub fn encode_screen_end_all(total_frames: u8) -> [u8; XINPUT_COMMAND_FRAME_LEN] {
    let mut frame = [0u8; XINPUT_COMMAND_FRAME_LEN];
    frame[0] = 0xA5;
    frame[1] = SCREEN_CMD_END_ALL;
    frame[2] = 0x07;
    frame[3] = 0x01;
    frame[4] = total_frames;
    frame[8] = byte_sum(&frame[1..8]);
    frame
}

/// 编码一条通用 XInput 命令帧(§2,总长 15 字节):
/// `A5 <cmd> <args…> <crc>` 零填充,crc = bytes `[0..13]` 之和 &0xFF
/// (**含 A5 头**,与屏幕四命令中段 crc 的"不含 A5"不同)。
///
/// 屏幕上传流程自身不用它;收尾"切回 DInput"的 `A5 17`(§1 verified)
/// 等常规 XInput 命令走这一入口。`args` 超过 13 字节时截断(同
/// [`crate::command::encode_command_frame`] 的纪律)。
pub fn encode_xinput_command(cmd: u8, args: &[u8]) -> [u8; XINPUT_COMMAND_FRAME_LEN] {
    let mut frame = [0u8; XINPUT_COMMAND_FRAME_LEN];
    frame[0] = 0xA5;
    frame[1] = cmd;
    for (slot, byte) in frame[2..14].iter_mut().zip(args) {
        *slot = *byte;
    }
    frame[14] = byte_sum(&frame[..14]);
    frame
}

/// 切回 DInput 的通用命令字节(`A5 17`,cmd 23;§1 verified 2026-09-04,
/// 也是 Space Station 的 "enter update mode")。发出后设备重枚举为
/// `04b4:2412`,发送侧不等应答;帧形态走
/// [`encode_xinput_command`](self::encode_xinput_command)(金样本
/// `generic_xinput_command_encodes_a5_17_switch_frame`)。
pub const CMD_SWITCH_TO_DINPUT: u8 = 0x17;

/// screen 应答里的 ret 字节:0 = ok(§6)。
pub const RET_OK: u8 = 0;

/// screen 应答里的 ret 字节:1 = resend,同一包重发(§6)。
pub const RET_RESEND: u8 = 1;

/// 64 字节 Xbox 输入报文里 vendor payload 的起始偏移(§2:offset 14)。
const VENDOR_PAYLOAD_OFFSET: usize = 14;

/// 一条 screen 应答(64 字节 Xbox 输入报文内,`r[14]=5A r[15]=A5`)。
///
/// 字段偏移照 §2:cmd = `r[16]`(D0..D3)、ret = `r[18]`、
/// size/offset = `r[19..20]` **大端**——D1 应答里它是下一包的 offset,
/// D0 应答里它是 size 回显,故一个字段两种角色。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScreenReply {
    /// 应答的命令字节。EndAll(D3)固件以 **D2** 应答(§6 quirk),
    /// 所以这里出现 D2 不代表 end 帧。
    pub cmd: u8,
    /// ret 字节:0 = ok([`RET_OK`])、1 = resend([`RET_RESEND`])。
    pub ret: u8,
    /// `r[19..20]` 大端:D1 = 下一包 offset,D0 = size 回显。
    pub size_or_offset: u16,
}

impl ScreenReply {
    /// 是否要求重发(ret = 1)。
    pub fn wants_resend(&self) -> bool {
        self.ret == RET_RESEND
    }
}

/// 解析一条 64 字节 Xbox 输入报文里的 screen 应答。
///
/// 判据照 §2:`r[14]==0x5A && r[15]==0xA5` 才是 screen 应答——
/// `r[14]==0xA5`(无 5A 前缀)是**普通命令应答**,不是 screen 帧,
/// 返回 `None`(不得 panic);普通输入报文、短于 r[20] 的缓冲同样
/// 返回 `None`。cmd 字节不做 D0..=D3 白名单:标签对已经唯一识别
/// screen 应答,固件以 D2 应答 EndAll 的 quirk 也要求解析器对 cmd
/// 字节宽容(调用方按语义对齐)。
pub fn parse_screen_reply(report: &[u8]) -> Option<ScreenReply> {
    // 读到 r[20](含)需要 21 字节;短于此的缓冲一概 None,不索引。
    if report.len() < 21 {
        return None;
    }
    let tag = report.get(VENDOR_PAYLOAD_OFFSET..VENDOR_PAYLOAD_OFFSET + 2)?;
    if tag != [0x5A, 0xA5] {
        return None;
    }
    Some(ScreenReply {
        cmd: report[16],
        ret: report[18],
        size_or_offset: u16::from_be_bytes([report[19], report[20]]),
    })
}

/// bytes 字节和 &0xFF。
fn byte_sum(bytes: &[u8]) -> u8 {
    (bytes.iter().fold(0u16, |acc, b| acc + u16::from(*b)) & 0xFF) as u8
}
