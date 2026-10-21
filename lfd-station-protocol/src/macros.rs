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
//!
//! # JSON 宏文件(定稿形态,CLI `macro write` 的输入)
//!
//! ```json
//! {
//!     "version": 1,
//!     "key": "M1",
//!     "enable": "press",
//!     "actions": [
//!         {"t_ms": 0,   "key": "A", "event": "press"},
//!         {"t_ms": 100, "key": "A", "event": "release"}
//!     ]
//! }
//! ```
//!
//! - `version`:目前只有 `1`;其他值拒绝(留扩展)。
//! - `key`:绑定键的人话名([`KeyId::name`],如 `M1`…`M6`/`C`/`Z`/
//!   `A`…);未知名字拒绝。
//! - `enable`:`none`(存储不触发)/`once`/`press`(按住执行)/
//!   `click`(点击切换),对应 enable 字节 0/1/2/3。
//! - `actions`:`t_ms` 是**累计**毫秒时间点(自宏开始),必须是 10ms
//!   整倍数、不降、≤ 655350ms;`event`:`press`/`release`;`key`
//!   同上。至少 1 步、至多 [`MAX_ACTIONS`] 步。
//! - 未知字段、缺字段、类型不对 → 人话错误([`MacroJsonError`]),
//!   解析层拒绝,不发任何帧。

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

/// JSON 宏文件里时间点的具体毛病(人话错误的细节)。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimePointProblem {
    /// 不是 10ms 整倍数。
    NotTickMultiple,
    /// 比上一步早。
    Decreasing,
    /// 超出 u16 × 10ms 的累计上限。
    TooLarge,
}

/// JSON 宏文件解析错误:严格解析,坏文件人话报错(不带位置猜测,
/// 路径如 `actions[1].key` 精确到字段)。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MacroJsonError {
    /// 不是合法 JSON(内容 = 语法错误详情)。
    InvalidJson(String),
    /// 顶层不是 JSON 对象。
    NotAnObject,
    /// 未知字段(路径 = 顶层字段名或 `actions[i].字段`)。
    UnknownField { path: String },
    /// 缺必填字段(路径同上)。
    MissingField { path: String },
    /// 字段类型不对(路径 + 期望类型的描述)。
    WrongType {
        path: String,
        expected: &'static str,
    },
    /// version 不是 1(留扩展,目前只有 1)。
    UnsupportedVersion { version: u64 },
    /// 键名字不在键表里。
    UnknownKey { path: String, name: String },
    /// enable 值不是 none/once/press/click。
    UnknownEnable { name: String },
    /// event 值不是 press/release。
    UnknownEvent { path: String, name: String },
    /// 动作序列为空(宏至少要有一步)。
    EmptyActions,
    /// 动作数超过每宏上限。
    TooManyActions { count: usize },
    /// 时间点非法(第几步 + 毫秒值 + 毛病)。
    BadTimePoint {
        index: usize,
        t_ms: u64,
        problem: TimePointProblem,
    },
}

impl std::fmt::Display for MacroJsonError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MacroJsonError::InvalidJson(detail) => {
                write!(f, "不是合法 JSON:{detail}")
            }
            MacroJsonError::NotAnObject => write!(f, "宏文件顶层必须是 JSON 对象"),
            MacroJsonError::UnknownField { path } => {
                write!(
                    f,
                    "未知字段 {path}(只认 version/key/enable/actions 与动作的 t_ms/key/event)"
                )
            }
            MacroJsonError::MissingField { path } => write!(f, "缺少必填字段 {path}"),
            MacroJsonError::WrongType { path, expected } => {
                write!(f, "字段 {path} 必须是{expected}")
            }
            MacroJsonError::UnsupportedVersion { version } => {
                write!(f, "宏文件版本 {version} 不受支持(目前只有 1)")
            }
            MacroJsonError::UnknownKey { path, name } => write!(
                f,
                "字段 {path} 的键名 {name} 不在键表里(名字以键表为准,如 M1/A/上)"
            ),
            MacroJsonError::UnknownEnable { name } => {
                write!(f, "enable 值 {name} 不认识(只能是 none/once/press/click)")
            }
            MacroJsonError::UnknownEvent { path, name } => write!(
                f,
                "字段 {path} 的 event 值 {name} 不认识(只能是 press/release)"
            ),
            MacroJsonError::EmptyActions => write!(f, "actions 为空:宏至少要有一步动作"),
            MacroJsonError::TooManyActions { count } => {
                write!(f, "动作数 {count} 超过每宏上限 {MAX_ACTIONS} 步")
            }
            MacroJsonError::BadTimePoint {
                index,
                t_ms,
                problem,
            } => {
                let why = match problem {
                    TimePointProblem::NotTickMultiple => {
                        format!("不是 {TICK_MS}ms 的整倍数(v3.0 固件只认 10ms 拍)")
                    }
                    TimePointProblem::Decreasing => "比上一步早(时间线必须不降)".to_string(),
                    TimePointProblem::TooLarge => {
                        format!("超出累计上限 {MAX_T_MS}ms(u16 × 10ms)")
                    }
                };
                write!(f, "actions[{index}] 的 t_ms {t_ms}ms 非法:{why}")
            }
        }
    }
}

impl std::error::Error for MacroJsonError {}

impl Macro {
    /// 严格解析 JSON 宏文件(形态见模块文档)。坏文件返回人话错误,
    /// 不产出任何 [`Macro`],调用方(CLI)在发帧前就能拒绝。
    pub fn from_json_str(text: &str) -> Result<Self, MacroJsonError> {
        let root: serde_json::Value =
            serde_json::from_str(text).map_err(|e| MacroJsonError::InvalidJson(e.to_string()))?;
        let obj = root.as_object().ok_or(MacroJsonError::NotAnObject)?;
        for field in obj.keys() {
            if !matches!(field.as_str(), "version" | "key" | "enable" | "actions") {
                return Err(MacroJsonError::UnknownField {
                    path: field.clone(),
                });
            }
        }

        let version = obj
            .get("version")
            .ok_or(MacroJsonError::MissingField {
                path: "version".into(),
            })?
            .as_u64()
            .ok_or(wrong_type("version", "整数"))?;
        if version != 1 {
            return Err(MacroJsonError::UnsupportedVersion { version });
        }

        let key_name = str_field(obj, "key", "key")?;
        let key = KeyId::from_name(key_name).ok_or(MacroJsonError::UnknownKey {
            path: "key".into(),
            name: key_name.into(),
        })?;

        let enable_name = str_field(obj, "enable", "enable")?;
        let enable = MacroEnable::from_name(enable_name).ok_or(MacroJsonError::UnknownEnable {
            name: enable_name.into(),
        })?;

        let items = obj
            .get("actions")
            .ok_or(MacroJsonError::MissingField {
                path: "actions".into(),
            })?
            .as_array()
            .ok_or(wrong_type("actions", "数组"))?;
        if items.is_empty() {
            return Err(MacroJsonError::EmptyActions);
        }
        if items.len() > MAX_ACTIONS {
            return Err(MacroJsonError::TooManyActions { count: items.len() });
        }

        let mut actions = Vec::with_capacity(items.len());
        for (index, item) in items.iter().enumerate() {
            let item_obj = item
                .as_object()
                .ok_or(wrong_type(&format!("actions[{index}]"), "对象"))?;
            for field in item_obj.keys() {
                if !matches!(field.as_str(), "t_ms" | "key" | "event") {
                    return Err(MacroJsonError::UnknownField {
                        path: format!("actions[{index}].{field}"),
                    });
                }
            }

            let t_path = format!("actions[{index}].t_ms");
            let t_ms = item_obj
                .get("t_ms")
                .ok_or(MacroJsonError::MissingField {
                    path: t_path.clone(),
                })?
                .as_u64()
                .ok_or(wrong_type(&t_path, "整数(毫秒)"))?;
            let problem = if t_ms % u64::from(TICK_MS) != 0 {
                Some(TimePointProblem::NotTickMultiple)
            } else if t_ms > u64::from(MAX_T_MS) {
                Some(TimePointProblem::TooLarge)
            } else if actions
                .last()
                .is_some_and(|prev: &MacroAction| t_ms < u64::from(prev.t_ms))
            {
                Some(TimePointProblem::Decreasing)
            } else {
                None
            };
            if let Some(problem) = problem {
                return Err(MacroJsonError::BadTimePoint {
                    index,
                    t_ms,
                    problem,
                });
            }

            let key_path = format!("actions[{index}].key");
            let action_key_name = str_field(item_obj, "key", &key_path)?;
            let action_key =
                KeyId::from_name(action_key_name).ok_or(MacroJsonError::UnknownKey {
                    path: key_path,
                    name: action_key_name.into(),
                })?;

            let event_path = format!("actions[{index}].event");
            let event_name = str_field(item_obj, "event", &event_path)?;
            let event = MacroEvent::from_name(event_name).ok_or(MacroJsonError::UnknownEvent {
                path: event_path,
                name: event_name.into(),
            })?;

            actions.push(MacroAction {
                t_ms: t_ms as u32,
                key: action_key,
                event,
            });
        }

        Ok(Self {
            key,
            enable,
            actions,
        })
    }
}

/// 取必填的字符串字段;缺字段/类型不对都给人话错误(path 用于报错,
/// 如 `"actions[0].key"`)。
fn str_field<'v>(
    obj: &'v serde_json::Map<String, serde_json::Value>,
    field: &str,
    path: &str,
) -> Result<&'v str, MacroJsonError> {
    obj.get(field)
        .ok_or_else(|| MacroJsonError::MissingField { path: path.into() })?
        .as_str()
        .ok_or_else(|| wrong_type(path, "字符串(引号包起来)"))
}

/// WrongType 的速记。
fn wrong_type(path: &str, expected: &'static str) -> MacroJsonError {
    MacroJsonError::WrongType {
        path: path.into(),
        expected,
    }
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
    InvalidMacroEvent {
        index: usize,
        action: usize,
        value: u8,
    },
    /// 偏移表项指向宏体之外(单位 = 4 字节)。
    BadOffset { index: usize, offset: usize },
    /// 相邻偏移倒挂或空槽(后一个起点 < 前一个起点,或槽 < 4 字节)。
    SlotsOutOfOrder {
        index: usize,
        start: usize,
        end: usize,
    },
    /// actionCount 声明的动作数放不进偏移表划出的槽。
    ActionCountMismatch {
        index: usize,
        declared: usize,
        available: usize,
    },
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
            MacroTableError::InvalidMacroKey { index, key } => {
                write!(f, "第 {index} 个宏的绑定键字节 {key} 不是 0..=31 的键 id")
            }
            MacroTableError::InvalidMacroEnable { index, value } => write!(
                f,
                "第 {index} 个宏的 enable 字节 {value} 不是 0(none)/1(once)/2(press)/3(click)"
            ),
            MacroTableError::InvalidMacroEvent {
                index,
                action,
                value,
            } => write!(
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
            MacroTableError::ActionCountMismatch {
                index,
                declared,
                available,
            } => write!(
                f,
                "第 {index} 个宏声明 {declared} 步动作,但偏移表只给它留了 {available} 字节"
            ),
            MacroTableError::TooManyMacros { count } => {
                write!(f, "宏数 {count} 超过上限 {MAX_MACROS}(SS4 MAX_HONG_NUMS)")
            }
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
            return Err(MacroTableError::BadOffset {
                index,
                offset: start,
            });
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
        let action_count = u16::from_le_bytes([self.blob[base + 1], self.blob[base + 2]]) as usize;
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
            let action_key =
                KeyId::from_index(self.blob[p + 2]).ok_or(MacroTableError::InvalidMacroKey {
                    index,
                    key: self.blob[p + 2],
                })?;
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
            return Err(MacroTableError::TooManyMacros {
                count: macros.len(),
            });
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
