//! vendor 命令通道(05 系)的出帧编码与应答判别。
//!
//! 事实来源:flydigi-apex4-linux `docs/PROTOCOL.md` "Command channel" 章节
//! 与参考实现 `apex4ds5/legacy.py`(全部实测自真机):
//!
//! - 出帧 = 12 字节 `[0x05, cmd, args...]`,零填充,写 DInput vendor 接口;
//! - 应答不是独立 report:它混在同一个 `0x04` 输入流里,以 byte 15 的
//!   命令回显标识(见 [`command_echo``])。

/// 命令帧 report id(`05` 系输出报告)。
pub const CMD_REPORT_ID: u8 = 0x05;

/// 命令帧总长:12 字节,不足零填充。
pub const COMMAND_FRAME_LEN: usize = 12;

/// 输入流 report id(`04` 系,命令应答也住在这里)。
pub const INPUT_REPORT_ID: u8 = 0x04;

/// 输入 report 最小长度:短于此的不是输入流帧。
pub const MIN_INPUT_REPORT_LEN: usize = 32;

/// 输入流中命令回显所在的字节偏移(0 起,report id 计为偏移 0)。
pub const ECHO_OFFSET: usize = 15;

/// 设备信息命令(236 = `0xEC`)。
pub const CMD_GET_DEVICE_INFO: u8 = 236;

/// 编码一条命令帧:`[0x05, cmd, args...]` 零填充至 12 字节。
///
/// `args` 超过 10 字节时截断(协议帧没有更长的形态,调用方协议错误
/// 在传输层校验报告前缀与长度时兜底)。
pub fn encode_command_frame(cmd: u8, args: &[u8]) -> [u8; COMMAND_FRAME_LEN] {
    let mut frame = [0u8; COMMAND_FRAME_LEN];
    frame[0] = CMD_REPORT_ID;
    frame[1] = cmd;
    for (slot, byte) in frame[2..].iter_mut().zip(args) {
        *slot = *byte;
    }
    frame
}

/// 是否为 0x04 输入流帧(长度 ≥32 且 report id 为 `0x04`)。
///
/// 参考实现 `is_input` 判据(legacy.py L160–L161):应答与普通输入
/// 都是这一形态,区别只在 byte 15。
pub fn is_input_report(data: &[u8]) -> bool {
    data.len() >= MIN_INPUT_REPORT_LEN && data[0] == INPUT_REPORT_ID
}

/// byte 是否属于已知命令回显集合 `(236, 235, 234, 231, 229, 51, 17)`
/// (legacy.py L169,实测所得)。
pub fn is_known_echo(byte: u8) -> bool {
    matches!(byte, 236 | 235 | 234 | 231 | 229 | 51 | 17)
}

/// 一帧输入流数据在应答哪条命令;普通输入帧返回 `None`。
///
/// 判据只有一条:byte 15 落在已知回显集合里(PROTOCOL.md "Command
/// channel")。普通输入帧的 byte 15 是加速度计 Z 高字节,偶数帧会
/// 碰撞进集合——这是协议固有的歧义,参考实现同样接受它;消除歧义
/// 靠等应答超时重试,不靠二次校验。
pub fn command_echo(data: &[u8]) -> Option<u8> {
    if !is_input_report(data) {
        return None;
    }
    let echo = data[ECHO_OFFSET];
    is_known_echo(echo).then_some(echo)
}
