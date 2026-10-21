//! config(790 B)blob 宏区(offset 230..768)的领域模型与编解码。
//!
//! 事实来源:笔记 06 §3.2 与 mac 项目 `docs/protocol.md` §4(同一逐字表,
//! 在 Apex 4 出厂 profile 上验证;参考实现 FlydigiKit
//! `GamepadConfig.decodeMacros/encodeMacros`):
//!
//! ```text
//! 230..768(538 B)
//!   [count u8][偏移表 5 × u8]      ← 头部 6 字节(count + maxMacros 偏移)
//!   逐宏(偏移单位 = 4 字节,相对头部之后):
//!     key u8                        ← 绑定键(ControllerKey id 0..=31)
//!     actionCount u16 LE
//!     enable u8(0 none/1 once/2 press/3 click)
//!     N × { t u16 LE(累计 ×10ms), key u8, event u8(0 松/1 按) }
//! ```
//!
//! - 头部 6 字节 = count + 5 个偏移(SS4 `MAX_HONG_NUMS = 5`,故
//!   偏移表 5 项);偏移表第 i 项 = 宏 i 的起始(4 字节单位);最后一个
//!   宏的结束固定为宏区末尾(偏移表里没有它)。
//! - 上限(SS4 常量):宏数 ≤ 5、每宏 ≤ 64 步;每宏 wire 大小
//!   4 + 4N 字节,全部宏体 ≤ 532 B。
//! - v3.0 的 t 单位是 10 ms(固件 ≥ 770 才是 1 ms,本机未见,不处理);
//!   领域视图 [`MacroAction::t_ms`] 直接持有累计毫秒时间点。
//!
//! 序列化纪律照参考实现:宏区是一个组,编辑(整表替换)时整区 538 B
//! 重写(0xFF 填充后写头部+宏体),宏区外字节逐字节保留。

use crate::keymap::KeyId;

/// 宏区在 config blob 内的起始偏移。
pub const MACRO_REGION_OFFSET: usize = 230;

/// 宏区总长(230..768)。
pub const MACRO_REGION_LEN: usize = 538;

/// 宏区结束偏移(不含)。
pub const MACRO_REGION_END: usize = MACRO_REGION_OFFSET + MACRO_REGION_LEN;

/// 宏数上限(SS4 常量 `MAX_HONG_NUMS`)。
pub const MAX_MACROS: usize = 5;

/// 每宏动作步数上限(SS4 常量)。
pub const MAX_ACTIONS: usize = 64;

/// t 的最小时间单位(v3.0:10 ms)。
pub const TICK_MS: u32 = 10;

/// 头部长度:count + `MAX_MACROS` 个偏移。
const HEADER_LEN: usize = MAX_MACROS + 1;

/// 宏体可用字节数(去掉头部)。
const BODY_LEN: usize = MACRO_REGION_LEN - HEADER_LEN;

/// 宏体容量(4 字节单位)。
const BODY_UNITS: usize = BODY_LEN / 4;

/// t(u16 ×10ms)能表达的最大累计毫秒数。
const MAX_T_MS: u32 = u16::MAX as u32 * TICK_MS;

/// 宏的使能模式(enable 字节;SS4 `MacroEnableType`)。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MacroEnable {
    /// 0:无(存储但不触发)。
    None,
    /// 1:单次。
    Once,
    /// 2:按住执行。
    Press,
    /// 3:点击切换。
    Click,
}

impl MacroEnable {
    /// enable 字节值。
    pub const fn as_byte(self) -> u8 {
        match self {
            MacroEnable::None => 0,
            MacroEnable::Once => 1,
            MacroEnable::Press => 2,
            MacroEnable::Click => 3,
        }
    }

    /// 从字节构造;非 0..=3 返回 `None`。
    pub const fn from_byte(value: u8) -> Option<Self> {
        match value {
            0 => Some(MacroEnable::None),
            1 => Some(MacroEnable::Once),
            2 => Some(MacroEnable::Press),
            3 => Some(MacroEnable::Click),
            _ => None,
        }
    }

    /// 人话名(JSON/显示共用)。
    pub const fn name(self) -> &'static str {
        match self {
            MacroEnable::None => "none",
            MacroEnable::Once => "once",
            MacroEnable::Press => "press",
            MacroEnable::Click => "click",
        }
    }

    /// 按人话名反查([`Self::name`] 的逆映射);未知名字返回 `None`。
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "none" => Some(MacroEnable::None),
            "once" => Some(MacroEnable::Once),
            "press" => Some(MacroEnable::Press),
            "click" => Some(MacroEnable::Click),
            _ => None,
        }
    }
}

/// 一步动作的按键事件(event 字节)。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MacroEvent {
    /// 0:松开。
    Release,
    /// 1:按下。
    Press,
}

impl MacroEvent {
    /// event 字节值。
    pub const fn as_byte(self) -> u8 {
        match self {
            MacroEvent::Release => 0,
            MacroEvent::Press => 1,
        }
    }

    /// 从字节构造;非 0/1 返回 `None`。
    pub const fn from_byte(value: u8) -> Option<Self> {
        match value {
            0 => Some(MacroEvent::Release),
            1 => Some(MacroEvent::Press),
            _ => None,
        }
    }

    /// 人话名(JSON/显示共用)。
    pub const fn name(self) -> &'static str {
        match self {
            MacroEvent::Release => "release",
            MacroEvent::Press => "press",
        }
    }

    /// 按人话名反查([`Self::name`] 的逆映射);未知名字返回 `None`。
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "release" => Some(MacroEvent::Release),
            "press" => Some(MacroEvent::Press),
            _ => None,
        }
    }
}

/// 一步动作:在累计时间点 `t_ms` 毫秒对 `key` 做 `event`。
///
/// wire 的 t 是累计 ×10ms;领域直接持有毫秒时间点(构造入口负责保证
/// `t_ms` 是 10ms 的整倍数且单调不降,见 [`MacroTable`] 的写入校验)。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MacroAction {
    /// 累计时间点(毫秒,自宏开始;0..=655350 且 10 的倍数)。
    pub t_ms: u32,
    pub key: KeyId,
    pub event: MacroEvent,
}

/// 一个宏:绑定在 `key` 上,使能 `enable`,动作序列按时间点排列。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Macro {
    /// 绑定键(执行该宏的物理键)。
    pub key: KeyId,
    pub enable: MacroEnable,
    pub actions: Vec<MacroAction>,
}

/// 宏区编解码错误:布局越界或畸形字节,结构化携带位置与原始值,
/// 宁可报错也不猜语义。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MacroTableError {
    /// blob 短于宏区末尾(len = 实际字节数)。
    BlobTooShort { len: usize },
    /// count 字节大于 5(SS4 `MAX_HONG_NUMS`)。
    InvalidMacroCount { count: u8 },
    /// 宏体 key 字节不是 0..=31 的键 id。
    InvalidMacroKey { index: usize, key: u8 },
    /// enable 字节不是 0..=3。
    InvalidMacroEnable { index: usize, value: u8 },
    /// 动作 event 字节不是 0/1。
    InvalidMacroEvent { index: usize, action: usize, value: u8 },
    /// 偏移表项指向宏体之外(单位 = 4 字节)。
    BadOffset { index: usize, offset: usize },
    /// 相邻偏移倒挂或空槽(后一个起点 < 前一个起点,或槽 < 4 字节)。
    SlotsOutOfOrder { index: usize, start: usize, end: usize },
    /// actionCount 声明的动作数放不进偏移表划出的槽。
    ActionCountMismatch { index: usize, declared: usize, available: usize },
    /// 写入的宏数超过 [`MAX_MACROS`]。
    TooManyMacros { count: usize },
    /// 写入的单个宏动作数超过 [`MAX_ACTIONS`]。
    TooManyActions { key: KeyId, count: usize },
    /// 写入的宏体装不进宏区(needed/available 单位 = 字节,含 6 字节头部)。
    RegionOverflow { needed: usize, available: usize },
    /// 写入的动作时间点不是 [`TICK_MS`] 整倍数(wire 无法精确表达)。
    TimeNotAligned { key: KeyId, index: usize, t_ms: u32 },
    /// 写入的动作时间点比上一步早(wire 的 t 是累计值,必须不降)。
    TimeDecreasing { key: KeyId, index: usize, t_ms: u32 },
    /// 写入的动作时间点超出 u16 × 10ms 能表达的累计上限。
    TimeTooLarge { key: KeyId, index: usize, t_ms: u32 },
}

impl std::fmt::Display for MacroTableError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MacroTableError::BlobTooShort { len } => write!(
                f,
                "blob 只有 {len} 字节,短于宏区末尾 {MACRO_REGION_END}(偏移 {MACRO_REGION_OFFSET} 起 {MACRO_REGION_LEN} 字节)"
            ),
            MacroTableError::InvalidMacroCount { count } => write!(
                f,
                "宏区 count 字节 {count} 大于上限 {MAX_MACROS}(SS4 MAX_HONG_NUMS)"
            ),
            MacroTableError::InvalidMacroKey { index, key } => write!(
                f,
                "第 {index} 个宏的绑定键字节 {key} 不是 0..=31 的键 id"
            ),
            MacroTableError::InvalidMacroEnable { index, value } => write!(
                f,
                "第 {index} 个宏的 enable 字节 {value} 不是 0(none)/1(once)/2(press)/3(click)"
            ),
            MacroTableError::InvalidMacroEvent { index, action, value } => write!(
                f,
                "第 {index} 个宏第 {action} 步动作的 event 字节 {value} 不是 0(松)/1(按)"
            ),
            MacroTableError::BadOffset { index, offset } => write!(
                f,
                "宏区偏移表第 {index} 项 {offset}(4 字节单位)指向宏体之外(容量 {BODY_UNITS})"
            ),
            MacroTableError::SlotsOutOfOrder { index, start, end } => write!(
                f,
                "宏区偏移表倒挂:第 {index} 个宏的槽位 {start}..{end}(4 字节单位)为空或错序"
            ),
            MacroTableError::ActionCountMismatch { index, declared, available } => write!(
                f,
                "第 {index} 个宏声明 {declared} 步动作,但偏移表只给它留了 {available} 字节"
            ),
            MacroTableError::TooManyMacros { count } => write!(
                f,
                "宏数 {count} 超过上限 {MAX_MACROS}(SS4 MAX_HONG_NUMS)"
            ),
            MacroTableError::TooManyActions { key, count } => write!(
                f,
                "键 {} 上的宏有 {count} 步动作,超过上限 {MAX_ACTIONS} 步",
                key.name()
            ),
            MacroTableError::RegionOverflow { needed, available } => write!(
                f,
                "宏区装不下:需要 {needed} 字节,只有 {available} 字节(减少宏或缩短动作序列)"
            ),
            MacroTableError::TimeNotAligned { key, index, t_ms } => write!(
                f,
                "键 {} 上宏的第 {index} 步动作时间点 {t_ms}ms 不是 {TICK_MS}ms 的整倍数,v3.0 固件只认 10ms 拍",
                key.name()
            ),
            MacroTableError::TimeDecreasing { key, index, t_ms } => write!(
                f,
                "键 {} 上宏的第 {index} 步动作时间点 {t_ms}ms 比上一步早(时间线必须不降)",
                key.name()
            ),
            MacroTableError::TimeTooLarge { key, index, t_ms } => write!(
                f,
                "键 {} 上宏的第 {index} 步动作时间点 {t_ms}ms 超出累计上限 {MAX_T_MS}ms(u16 × 10ms)",
                key.name()
            ),
        }
    }
}

impl std::error::Error for MacroTableError {}

/// 790B config blob 宏区的结构化视图:持有整份 blob,解析期整区校验;
/// 编辑(整表写入)只重写宏区 538 字节,其余字节逐字节保留。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MacroTable {
    blob: Vec<u8>,
}

impl MacroTable {
    /// 解析 blob 的宏区。blob 至少要覆盖宏区(≥ 768 字节),畸形布局
    /// 在构造期就报结构化错误。
    pub fn parse(blob: &[u8]) -> Result<Self, MacroTableError> {
        if blob.len() < MACRO_REGION_END {
            return Err(MacroTableError::BlobTooShort { len: blob.len() });
        }
        let count = blob[MACRO_REGION_OFFSET];
        if usize::from(count) > MAX_MACROS {
            return Err(MacroTableError::InvalidMacroCount { count });
        }
        let table = Self {
            blob: blob.to_vec(),
        };
        // 整区解码一遍,畸形布局在构造期就报错。
        for index in 0..table.macro_count() {
            table.decode_macro(index)?;
        }
        Ok(table)
    }

    /// 宏区 count 字节(0..=5,parse 已校验)。
    fn macro_count(&self) -> usize {
        self.blob[MACRO_REGION_OFFSET] as usize
    }

    /// 宏 i 的槽位范围(4 字节单位,相对头部之后);最后一个宏的结束
    /// 固定为宏区末尾(偏移表里没有它的终点)。
    fn slot(&self, index: usize) -> Result<(usize, usize), MacroTableError> {
        let start = self.blob[MACRO_REGION_OFFSET + 1 + index] as usize;
        if start > BODY_UNITS {
            return Err(MacroTableError::BadOffset { index, offset: start });
        }
        let end = if index + 1 < self.macro_count() {
            let end = self.blob[MACRO_REGION_OFFSET + 2 + index] as usize;
            if end > BODY_UNITS {
                return Err(MacroTableError::BadOffset { index, offset: end });
            }
            end
        } else {
            BODY_UNITS
        };
        // 每个宏至少要放下 4 字节头(key + actionCount + enable)。
        if end <= start {
            return Err(MacroTableError::SlotsOutOfOrder { index, start, end });
        }
        Ok((start, end))
    }

    /// 解码宏 i 为领域类型。
    fn decode_macro(&self, index: usize) -> Result<Macro, MacroTableError> {
        let (start, end) = self.slot(index)?;
        let base = MACRO_REGION_OFFSET + HEADER_LEN + start * 4;
        let slot_len = (end - start) * 4;
        let key = KeyId::from_index(self.blob[base]).ok_or(MacroTableError::InvalidMacroKey {
            index,
            key: self.blob[base],
        })?;
        let action_count =
            u16::from_le_bytes([self.blob[base + 1], self.blob[base + 2]]) as usize;
        // 声明的动作放不进槽 = 布局自相矛盾(最后一个宏的槽到宏区末尾,
        // 尾部 0xFF 填充不影响:只按 actionCount 读,不多读)。
        if 4 + action_count * 4 > slot_len {
            return Err(MacroTableError::ActionCountMismatch {
                index,
                declared: action_count,
                available: slot_len,
            });
        }
        let enable = MacroEnable::from_byte(self.blob[base + 3]).ok_or(
            MacroTableError::InvalidMacroEnable {
                index,
                value: self.blob[base + 3],
            },
        )?;
        let mut actions = Vec::with_capacity(action_count);
        for j in 0..action_count {
            let p = base + 4 + j * 4;
            let ticks = u16::from_le_bytes([self.blob[p], self.blob[p + 1]]);
            let action_key = KeyId::from_index(self.blob[p + 2]).ok_or(
                MacroTableError::InvalidMacroKey { index, key: self.blob[p + 2] },
            )?;
            let event = MacroEvent::from_byte(self.blob[p + 3]).ok_or(
                MacroTableError::InvalidMacroEvent {
                    index,
                    action: j,
                    value: self.blob[p + 3],
                },
            )?;
            actions.push(MacroAction {
                t_ms: ticks as u32 * TICK_MS,
                key: action_key,
                event,
            });
        }
        Ok(Macro {
            key,
            enable,
            actions,
        })
    }

    /// 宏区的结构化视图(按 count 顺序;空表 = 空向量)。
    pub fn macros(&self) -> Vec<Macro> {
        (0..self.macro_count())
            .map(|index| {
                self.decode_macro(index)
                    .expect("parse 已校验整区,宏必能解码")
            })
            .collect()
    }

    /// 整表写入:重算 count 与偏移表,整区重写(0xFF 填充后写头部+
    /// 宏体,照参考实现 encodeMacros),宏区外字节逐字节保留。
    ///
    /// 上限与时间点校验在改动任何字节**之前**完成(前置拒绝,发帧前
    /// 报错):宏数 ≤ [`MAX_MACROS`]、每宏 ≤ [`MAX_ACTIONS`] 步、宏体
    /// ≤ 532 B、每步 t_ms 是 [`TICK_MS`] 整倍数且 ≤ 655350、时间线
    /// 不降。
    pub fn set_macros(&mut self, macros: &[Macro]) -> Result<(), MacroTableError> {
        let region = Self::encode_region(macros)?;
        self.blob[MACRO_REGION_OFFSET..MACRO_REGION_END].copy_from_slice(&region);
        Ok(())
    }

    /// 单宏 upsert:按绑定键替换已有宏或追加新宏(其余宏保持),
    /// 校验与拒绝语义同 [`Self::set_macros`]。
    pub fn set_macro(&mut self, macro_: Macro) -> Result<(), MacroTableError> {
        let mut macros = self.macros();
        match macros.iter().position(|m| m.key == macro_.key) {
            Some(at) => macros[at] = macro_,
            None => macros.push(macro_),
        }
        self.set_macros(&macros)
    }

    /// 把宏表编码成 538 字节宏区。所有校验通过才产出字节(拒绝 =
    /// 错误,调用方 blob 不动)。
    fn encode_region(macros: &[Macro]) -> Result<Vec<u8>, MacroTableError> {
        if macros.len() > MAX_MACROS {
            return Err(MacroTableError::TooManyMacros { count: macros.len() });
        }
        let mut region = vec![0xFF; MACRO_REGION_LEN];
        let mut head = [0u8; HEADER_LEN];
        head[0] = macros.len() as u8;
        let mut body = Vec::new();
        let mut offset_units = 0usize;
        for (index, m) in macros.iter().enumerate() {
            if m.actions.len() > MAX_ACTIONS {
                return Err(MacroTableError::TooManyActions {
                    key: m.key,
                    count: m.actions.len(),
                });
            }
            for (action_index, a) in m.actions.iter().enumerate() {
                if a.t_ms % TICK_MS != 0 {
                    return Err(MacroTableError::TimeNotAligned {
                        key: m.key,
                        index: action_index,
                        t_ms: a.t_ms,
                    });
                }
                if a.t_ms > MAX_T_MS {
                    return Err(MacroTableError::TimeTooLarge {
                        key: m.key,
                        index: action_index,
                        t_ms: a.t_ms,
                    });
                }
                if action_index > 0 && a.t_ms < m.actions[action_index - 1].t_ms {
                    return Err(MacroTableError::TimeDecreasing {
                        key: m.key,
                        index: action_index,
                        t_ms: a.t_ms,
                    });
                }
            }
            // 偏移表第 i+1 项 = 宏 i 的起点(4 字节单位);后面宏的起点
            // 在写完前一个宏后链式累出(最后一个宏的终点不在表里)。
            if index + 1 < macros.len() {
                offset_units += 1 + m.actions.len();
                head[index + 2] = offset_units as u8;
            }
            body.push(m.key.index());
            body.extend_from_slice(&(m.actions.len() as u16).to_le_bytes());
            body.push(m.enable.as_byte());
            // wire 的 t 是累计 ×10ms;领域持有的就是累计毫秒时间点,
            // 直接换算成拍数写 u16 LE。
            for a in &m.actions {
                body.extend_from_slice(&((a.t_ms / TICK_MS) as u16).to_le_bytes());
                body.push(a.key.index());
                body.push(a.event.as_byte());
            }
        }
        if HEADER_LEN + body.len() > MACRO_REGION_LEN {
            return Err(MacroTableError::RegionOverflow {
                needed: HEADER_LEN + body.len(),
                available: MACRO_REGION_LEN,
            });
        }
        region[..HEADER_LEN].copy_from_slice(&head);
        region[HEADER_LEN..HEADER_LEN + body.len()].copy_from_slice(&body);
        Ok(region)
    }

    /// 序列化回 config blob:宏区外字节逐字节保留(含未建模区)。
    pub fn to_blob(&self) -> Vec<u8> {
        self.blob.clone()
    }
}
