//! LED 灯效 blob(500 字节)的领域模型与编码。
//!
//! 事实来源:笔记 06 §2、space-station-mac `docs/protocol.md` §5/§12 与
//! 参考实现 `LEDConfig.swift`(Space Station `ConvertLedConfigToBean`
//! 对 k2 的编码,逐条照抄):
//!
//! - 头部 20 字节:版本 `00 02`、type(ClickFeedback)、loopStart(0)、
//!   loopEnd(随 mode 配)、speed、brightness、rgb_num(4)、mode、
//!   reserved 11 字节 FF;
//! - 20..500:16 组 × 10 单元 × (R,G,B),**每通道 0–100(%)不是 0–255**;
//! - 固件循环各组 `loopStart…loopEnd` 单元,故 loopEnd 必须随 mode 配
//!   (残留的 loopEnd 会让"恒亮"颜色脉动)。

/// LED blob 总长(500 字节)。
pub const LED_BLOB_LEN: usize = 500;

/// 激活的 LED 组数(Apex 4 为 4;blob 里共 16 组槽位)。
pub const LED_ACTIVE_GROUPS_APEX4: usize = 4;

/// blob 内 LED 组槽位总数。
pub const LED_GROUP_SLOTS: usize = 16;

/// 每组单元数。
pub const LED_UNITS_PER_GROUP: usize = 10;

/// 出厂默认 speed(loop time;MP §5 观测值)。
pub const DEFAULT_SPEED: u8 = 50;

/// 出厂默认 brightness(MP §5 观测值)。
pub const DEFAULT_BRIGHTNESS: u8 = 50;

/// Space Station `LedType` 中我们能够按文档构造的模式。
///
/// Flow(1)被 Space Station 从 k2 模式列表排除(硬件上播放得像 Breath)、
/// Feedback(4)只属于 Vader 4——两者都不暴露,见 docs/verified.md 待定清单。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LedMode {
    /// 呼吸(mode 2):偶数单元放色、奇数放黑,loopEnd = 2n−1。
    Breath,
    /// 渐变(mode 3):单元 0…n−1,loopEnd = n−1。多色即"彩虹"。
    Gradient,
    /// 恒亮(mode 5):每个单元 = 该色,loopEnd 0。
    On,
    /// 关灯(mode 6):还要把每个单元清零(loop 0…0)。
    Close,
    /// 出厂灯效(mode 7):复制出厂 profile 的 loop 与颜色
    /// (loop 0…2,单元蓝/红/绿,4 组)。
    Default,
}

impl LedMode {
    /// blob 头部 `[8]` 的 mode 字节(Space Station `LedType` 值)。
    pub fn mode_byte(self) -> u8 {
        match self {
            LedMode::Breath => 2,
            LedMode::Gradient => 3,
            LedMode::On => 5,
            LedMode::Close => 6,
            LedMode::Default => 7,
        }
    }
}

/// 一种颜色:每通道 0–100(%),不是 0–255(协议如此)。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    /// 直接按百分比构造;超出 100 的通道截到 100(参考实现 `Unit.init` 同样 min)。
    pub const fn from_percent(r: u8, g: u8, b: u8) -> Self {
        Self {
            r: if r > 100 { 100 } else { r },
            g: if g > 100 { 100 } else { g },
            b: if b > 100 { 100 } else { b },
        }
    }

    /// 从 8 位 sRGB 换算到百分比:参考实现 `Unit(rgb8:)` 用
    /// `Int(c) * 100 / 255` 截断除法,逐字照抄。
    pub const fn from_rgb8(r: u8, g: u8, b: u8) -> Self {
        Self::from_percent(
            (r as u16 * 100 / 255) as u8,
            (g as u16 * 100 / 255) as u8,
            (b as u16 * 100 / 255) as u8,
        )
    }

    /// 全黑(呼吸模式的"凹陷"单元、关灯、未激活组都用它)。
    pub const BLACK: Self = Self { r: 0, g: 0, b: 0 };
}

/// 一个待写入的灯效:mode + 颜色表 + 速度/亮度。
///
/// 颜色数约束(Space Station UI,MP §12):Gradient 2–5、Breath 1–5、
/// On 1、Default/Close 0;违反时 [`Self::to_blob`] 报错,不猜布局。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LedEffect {
    pub mode: LedMode,
    pub colors: Vec<Rgb>,
    /// 循环速度(loop time)0–100。
    pub speed: u8,
    /// 亮度 0–100。
    pub brightness: u8,
}

/// 灯效编码错误:布局文档不足以支撑的参数组合,宁可报错也不猜。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LedEncodeError {
    /// 颜色数不符合该 mode 的约束(实际数,要求区间)。
    ColorCount { mode: LedMode, got: usize },
    /// speed/brightness 超出 0–100。
    ValueOutOfRange { field: &'static str, got: u8 },
}

impl std::fmt::Display for LedEncodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LedEncodeError::ColorCount { mode, got } => {
                let (lo, hi) = mode.color_count_range();
                write!(f, "{got:?} 个颜色不符合模式 {mode:?} 的要求({lo}–{hi} 个)")
            }
            LedEncodeError::ValueOutOfRange { field, got } => {
                write!(f, "{field} 必须在 0–100,实际 {got}")
            }
        }
    }
}

impl std::error::Error for LedEncodeError {}

impl LedMode {
    /// 该 mode 允许的颜色数区间(Space Station UI 限制,MP §12)。
    pub fn color_count_range(self) -> (usize, usize) {
        match self {
            LedMode::Gradient => (2, 5),
            LedMode::Breath => (1, 5),
            LedMode::On => (1, 1),
            LedMode::Close | LedMode::Default => (0, 0),
        }
    }
}

/// 头部保留区(9..20)的 11 个 FF。
const RESERVED: [u8; 11] = [0xff; 11];

impl LedEffect {
    /// 编码成 500 字节 LED blob。
    ///
    /// 只做布局文档足以支撑的编码;每个激活组(4 组)得到相同的单元表,
    /// 未激活组保持全零——与参考实现对 k2 的编码一致。
    pub fn to_blob(&self) -> Result<[u8; LED_BLOB_LEN], LedEncodeError> {
        for (field, value) in [("speed", self.speed), ("brightness", self.brightness)] {
            if value > 100 {
                return Err(LedEncodeError::ValueOutOfRange { field, got: value });
            }
        }
        let (lo, hi) = self.mode.color_count_range();
        if self.colors.len() < lo || self.colors.len() > hi {
            return Err(LedEncodeError::ColorCount {
                mode: self.mode,
                got: self.colors.len(),
            });
        }

        let mut blob = [0u8; LED_BLOB_LEN];
        blob[0..2].copy_from_slice(&[0x00, 0x02]); // version(observed 00 02,照抄字节序)
        blob[2] = 0; // type/ClickFeedback:仅 Feedback 模式为 1(该模式不暴露)
        blob[3] = 0; // loopStart 恒 0
        blob[4] = self.loop_end();
        blob[5] = self.speed;
        blob[6] = self.brightness;
        blob[7] = LED_ACTIVE_GROUPS_APEX4 as u8;
        blob[8] = self.mode.mode_byte();
        blob[9..20].copy_from_slice(&RESERVED);

        let units = self.units();
        // Close 要把全部 16 组清零;其余模式只填激活组(未激活组保持全零,
        // Default 的出厂色也只进激活组——参考实现 setFactoryDefault 如此)。
        let group_slots = if self.mode == LedMode::Close {
            LED_GROUP_SLOTS
        } else {
            LED_ACTIVE_GROUPS_APEX4
        };
        for group in 0..group_slots {
            for (unit, colour) in units.iter().enumerate() {
                let offset = 20 + group * LED_UNITS_PER_GROUP * 3 + unit * 3;
                blob[offset..offset + 3].copy_from_slice(&[colour.r, colour.g, colour.b]);
            }
        }
        Ok(blob)
    }

    /// 头部 `[4]` loopEnd:固件循环 loopStart…loopEnd 单元,必须随 mode 配。
    fn loop_end(&self) -> u8 {
        match self.mode {
            LedMode::On | LedMode::Close => 0,
            LedMode::Gradient => (self.colors.len() - 1) as u8,
            LedMode::Breath => (self.colors.len() * 2 - 1) as u8,
            // 出厂 profile 的 loop 是 0…2(k2 default_mapping_*.dat)
            LedMode::Default => 2,
        }
    }

    /// 一组 LED 的 10 个单元颜色表(每个激活组相同)。
    fn units(&self) -> [Rgb; LED_UNITS_PER_GROUP] {
        let mut units = [Rgb::BLACK; LED_UNITS_PER_GROUP];
        match self.mode {
            // On:每个单元 = 该色
            LedMode::On => units = [self.colors[0]; LED_UNITS_PER_GROUP],
            // Gradient:单元 0…n−1 依次放色
            LedMode::Gradient => {
                for (unit, colour) in self.colors.iter().enumerate() {
                    units[unit] = *colour;
                }
            }
            // Breath:偶数单元放色、奇数放黑(黑是"凹陷")
            LedMode::Breath => {
                for (i, colour) in self.colors.iter().enumerate() {
                    units[i * 2] = *colour;
                }
            }
            // Close:全黑(固件否则会继续播上一版颜色);Default:前 3 单元
            // 蓝/红/绿(出厂 profile 的颜色,mode 7 + 全黑单元 = 一片黑)
            LedMode::Close => {}
            LedMode::Default => {
                let factory = [
                    Rgb::from_percent(0, 0, 100),
                    Rgb::from_percent(100, 0, 0),
                    Rgb::from_percent(0, 100, 0),
                ];
                units[..factory.len()].copy_from_slice(&factory);
            }
        }
        units
    }
}

// ---------------------------------------------------------------------------
// 分块写传输:05 E7 start + 05 33 data。
// ---------------------------------------------------------------------------

/// 每个 parcel 承载的 blob 字节数。
pub const LED_PARCEL_LEN: usize = 10;

/// 500 B LED blob 的 parcel 数。
pub const LED_PARCEL_COUNT: usize = LED_BLOB_LEN / LED_PARCEL_LEN;

/// 编码写 start 帧:`05 E7 <cfgId> <N>` 零填充至 14 字节。
///
/// `cfgId` 0..3 = 4 个手柄槽(4..7 是 NS 模式 profile);`parcel_count`
/// 是即将发送的 parcel 总数(500 B blob = 50)。帧长与参考实现一致
/// (`writeParcels` 的 header 同为 14 字节,短写在部分方言下被忽略)。
pub fn encode_led_write_start(
    cfg_id: u8,
    parcel_count: u8,
) -> [u8; crate::command::PARCEL_FRAME_LEN] {
    let mut frame = [0u8; crate::command::PARCEL_FRAME_LEN];
    frame[0] = crate::command::CMD_REPORT_ID;
    frame[1] = crate::command::CMD_WRITE_LED_START;
    frame[2] = cfg_id;
    frame[3] = parcel_count;
    frame
}

/// 编码一个数据 parcel 帧:`05 33 <10 B> A0 <idx>`。
///
/// `index` 是 **0-based** 发送序号(参考实现 `UInt8(i)`);固件 ack 里
/// 回的序号是 1-based,相差 1,由 [`parse_led_write_ack`] 的调用方核对。
pub fn encode_led_parcel(
    index: u8,
    data: &[u8; LED_PARCEL_LEN],
) -> [u8; crate::command::PARCEL_FRAME_LEN] {
    let mut frame = [0u8; crate::command::PARCEL_FRAME_LEN];
    frame[0] = crate::command::CMD_REPORT_ID;
    frame[1] = crate::command::CMD_WRITE_LED_DATA;
    frame[2..12].copy_from_slice(data);
    frame[12] = crate::command::SPECIFY_CONFIG_ID;
    frame[13] = index;
    frame
}

/// 解码一条 LED/config 分块写 ack:返回 `r[3]` 的 parcel 序号。
///
/// - 头包 ack 为 `0xFF`;
/// - 数据 parcel ack 是 **1-based** 序号(实测 2026-09-01,fw 6.8.3.0,
///   DInput;笔记 06 §1);
/// - 回显不属于写应答族(或不是输入帧)时返回 `None`。
pub fn parse_led_write_ack(reply: &[u8]) -> Option<u8> {
    let echo = crate::command::command_echo(reply)?;
    if !crate::command::is_write_ack_echo(echo) {
        return None;
    }
    Some(reply[LED_ACK_INDEX_OFFSET])
}

/// 写 ack 里 parcel 序号所在的输入帧偏移(笔记 06 §1:DInput 的 ack 在
/// `r[3]`;对照 E5 读 parcel 的序号同样在 r[3]、数据在 r[5..14])。
pub const LED_ACK_INDEX_OFFSET: usize = 3;
