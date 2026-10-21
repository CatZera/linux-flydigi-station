//! Apex 4 vendor 输入报文(report id `0x04`,32 字节)解码。
//!
//! 事实来源:flydigi-apex4-linux `docs/PROTOCOL.md` 输入报文逐字节表
//! (Linux 实测布局)+ 调研笔记 03。字节偏移一律 0 起、report id 即偏移 0。
//!
//! 已知陷阱(逐条对照,勿"顺手修正"):
//! - **背键位序 ≠ 物理序**:byte 7 的 bits 3,5,4,2 从左到右对应 M1..M4
//!   (参考实现按键序实测两次确认);
//! - **Home 不是 gamepad 按钮**:byte 8 bit 3,描述符 Consumer page,
//!   evdev 上是 `KEY_RED`、`BTN_MODE` 恒空——只能从这里读;
//! - **gyro yaw 的 int16 不连续**:低半在 byte 18、高半在 byte 20
//!   (中间隔着右摇杆 Y);12-bit yaw 拷贝(bytes 4–6)是冗余字段,不读;
//! - 摇杆 17/19 = 左、21/22 = 右(2026-10-22 有线实机裁决:首跑发现
//!   左右反,macOS §9 布局为真;PROTOCOL.md 的底座口径相反——疑底座/
//!   有线差异或 LP 误记,见 docs/verified.md R8)。
//!
//! 命令应答帧混在同一条 0x04 输入流里,以 byte 15 的命令回显判别;
//! 判别与已知命令号表归 [`crate::command`](工单 02)所有,
//! [`is_command_reply`] 只是它在本模块的门面。

pub use crate::command::INPUT_REPORT_ID;
/// vendor 输入报文总长(含 report id;等于 `command::MIN_INPUT_REPORT_LEN`)。
pub const INPUT_REPORT_LEN: usize = 32;

/// 一帧解码后的全部输入状态。
///
/// 按键命名沿用厂商/空间站语义(A/B/X/Y Xbox 布局),到 DualSense 的
/// cross/circle/square/triangle 映射由中继层完成。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VendorInput {
    // byte 9:dpad 与面键
    pub dpad_up: bool,
    pub dpad_right: bool,
    pub dpad_down: bool,
    pub dpad_left: bool,
    pub a: bool,
    pub b: bool,
    pub x: bool,
    pub select: bool,
    // byte 10
    pub y: bool,
    pub start: bool,
    pub lb: bool,
    pub rb: bool,
    /// L2 按下(数字);模拟量在 [`Self::l2`]。
    pub l2_pressed: bool,
    /// R2 按下(数字);模拟量在 [`Self::r2`]。
    pub r2_pressed: bool,
    pub l3: bool,
    pub r3: bool,
    // byte 8
    /// Home 键(Consumer page,仅 vendor 流可读)。
    pub home: bool,
    // byte 7
    /// 背键 M1..M4,**物理左→右**;对应 bits 3,5,4,2(位序≠物理序)。
    pub paddles: [bool; 4],
    // 摇杆 0..255,0x7f 中心
    /// 左摇杆 (X, Y) = bytes 17, 19(2026-10-22 有线实机裁决)。
    pub left_stick: (u8, u8),
    /// 右摇杆 (X, Y) = bytes 21, 22。
    pub right_stick: (u8, u8),
    // 线性扳机 0..255
    pub l2: u8,
    pub r2: u8,
    // IMU 原始读数(校准与映射归工单 04)
    pub gyro_pitch: i16,
    /// 低半在 byte 18、高半在 byte 20(不连续)。
    pub gyro_yaw: i16,
    pub gyro_roll: i16,
    /// 加速度计 X, Y, Z(int16 LE,bytes 11–16)。
    pub accel: [i16; 3],
}

/// 判断一帧是否为合法 vendor 输入报文(长度与 report id)——
/// 即 [`crate::command::is_input_report`],命令应答与普通输入同形态。
fn is_input(data: &[u8]) -> bool {
    crate::command::is_input_report(data)
}

/// 解码一帧 vendor 输入报文。
///
/// 非 0x04 或不足 32 字节返回 `None`(安静拒绝:hidraw 上同一节点
/// 可能读到别的形态,调用方跳过即可)。命令应答帧同样能解出字节,
/// 是否跳过由调用方用 [`is_command_reply`] 决定。
pub fn decode_input(data: &[u8]) -> Option<VendorInput> {
    if !is_input(data) {
        return None;
    }
    let s16 = |lo: usize, hi: usize| -> i16 { i16::from_le_bytes([data[lo], data[hi]]) };
    let bit = |byte: usize, b: u8| data[byte] & (1 << b) != 0;

    // 背键:M1..M4 物理左→右 = bits 3,5,4,2
    let flags = data[7];
    let paddle = |b: u8| flags & (1 << b) != 0;
    Some(VendorInput {
        dpad_up: bit(9, 0),
        dpad_right: bit(9, 1),
        dpad_down: bit(9, 2),
        dpad_left: bit(9, 3),
        a: bit(9, 4),
        b: bit(9, 5),
        x: bit(9, 7),
        select: bit(9, 6),
        y: bit(10, 0),
        start: bit(10, 1),
        lb: bit(10, 2),
        rb: bit(10, 3),
        l2_pressed: bit(10, 4),
        r2_pressed: bit(10, 5),
        l3: bit(10, 6),
        r3: bit(10, 7),
        home: bit(8, 3),
        paddles: [paddle(3), paddle(5), paddle(4), paddle(2)],
        left_stick: (data[17], data[19]),
        right_stick: (data[21], data[22]),
        l2: data[23],
        r2: data[24],
        gyro_pitch: s16(26, 27),
        gyro_yaw: s16(18, 20), // 不连续:低 18、高 20
        gyro_roll: s16(29, 30),
        accel: [s16(11, 12), s16(13, 14), s16(15, 16)],
    })
}

/// 判断一帧 0x04 报文是否为命令应答(byte 15 命令回显命中已知命令号)。
///
/// 上电初期手柄"先应答命令、数秒后才开始流式",这些帧不是输入状态,
/// 中继据此跳过。判据本体是 [`crate::command::command_echo`]
/// (命令号表归工单 02 所有,本模块只做门面);注意它是参考实现的
/// 启发式:byte 15 在输入帧里是加速度计 Z 的低字节,运动中恰好
/// 等于某命令号时会误判跳过一帧——参考实现接受该代价,移植保持一致。
pub fn is_command_reply(data: &[u8]) -> bool {
    crate::command::command_echo(data).is_some()
}
