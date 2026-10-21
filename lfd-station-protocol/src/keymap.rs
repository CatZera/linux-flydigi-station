//! config(790 B)blob 键表区(offset 13..108)的领域模型与编解码。
//!
//! 事实来源:笔记 06 §3.1 与 mac 项目 `docs/protocol.md` §4(同一逐字表,
//! 在 Apex 4 出厂 profile 上验证):
//!
//! - 键表区 13..108 = **32 项 × 3 字节 (target, turboEnable, turboFreq)**,
//!   行号 = ControllerKey id 0…31;
//! - target:`0xFF` 或**自身 id** = identity(本体)、`0x20` = 宏、
//!   `0xFE` = 键鼠、其他 = 重映射到该键 id;
//! - turbo:`turboFreq > 0` 且 enable > 0 才是连发激活;enable
//!   0 关 / 1 press(按住连发)/ 2 click(点击切换);
//! - 键序与名字以 SS4 `ControllerKey` 0..31 为准
//!   (spacestation4-analysis.md:Up 0 … Back 28;26/29/30/31 无 SS4
//!   名字,用 `key<N>` 占位,不猜)。
//!
//! 序列化纪律照参考实现(`GamepadConfig.bytes`):只重写被编辑的行,
//! 其余字节(含未建模区)逐字节保留。

/// 一个物理键的 id:0..=31,对应 SS4 `ControllerKey` 键序。
///
/// id ↔ 人话名是一张静态表([`Self::name`]);26/29/30/31 在 SS4 枚举里
/// 无名字,占位 `key26`/`key29`/`key30`/`key31`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct KeyId(u8);

impl KeyId {
    /// 合法 id 上限(含)。
    pub const MAX_INDEX: u8 = 31;

    /// 按 id 构造;越界(> 31)返回 `None`。
    pub const fn from_index(index: u8) -> Option<Self> {
        if index <= Self::MAX_INDEX {
            Some(Self(index))
        } else {
            None
        }
    }

    /// id 本身(0..=31)。
    pub const fn index(self) -> u8 {
        self.0
    }

    /// 键的人话名(静态表)。名字考证不出的 id 用 `key<N>` 占位。
    pub const fn name(self) -> &'static str {
        match self.0 {
            0 => "上",
            1 => "右",
            2 => "下",
            3 => "左",
            4 => "A",
            5 => "B",
            6 => "Select",
            7 => "X",
            8 => "Y",
            9 => "Start",
            10 => "L1",
            11 => "R1",
            12 => "L2",
            13 => "R2",
            14 => "L3",
            15 => "R3",
            16 => "C",
            17 => "Z",
            18 => "M1",
            19 => "M2",
            20 => "M3",
            21 => "M4",
            22 => "M5",
            23 => "M6",
            24 => "Fn",
            25 => "Turbo",
            26 => "key26",
            27 => "PS",
            28 => "Back",
            29 => "key29",
            30 => "key30",
            31 => "key31",
            _ => "key?",
        }
    }

    /// 按人话名反查([`Self::name`] 的逆映射);未知名字返回 `None`。
    pub fn from_name(name: &str) -> Option<Self> {
        for index in 0..=Self::MAX_INDEX {
            let key = Self::from_index(index)?;
            if key.name() == name {
                return Some(key);
            }
        }
        None
    }
}

// ---------------------------------------------------------------------------
// 键表区解析与序列化。
// ---------------------------------------------------------------------------

/// 键表区在 config blob 内的起始偏移。
pub const KEY_TABLE_OFFSET: usize = 13;

/// 键表区总长(32 行 × 3 字节)。
pub const KEY_TABLE_LEN: usize = 96;

/// 键表区结束偏移(不含)。
pub const KEY_TABLE_END: usize = KEY_TABLE_OFFSET + KEY_TABLE_LEN;

/// 键表行数(= 键 id 0..=31)。
pub const KEY_COUNT: usize = 32;

/// 一个键的 target 语义(行首字节;笔记 06 §3.1)。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyTarget {
    /// 本体:target = `0xFF` 或自身 id。
    Identity,
    /// 重映射到另一键(target = 该键 id,含占位名键)。
    Remap(KeyId),
    /// 宏(target = `0x20`):执行绑定在该键上的宏。
    Macro,
    /// 键鼠(target = `0xFE`):pad 侧固件行为,vendor 流仍会上报该键。
    KeyboardMouse,
}

/// 连发(turbo)三态(turboEnable 字节)。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurboEnable {
    /// 0:关。
    Close,
    /// 1:按住连发。
    Press,
    /// 2:点击切换。
    Click,
}

impl TurboEnable {
    /// turboEnable 字节值。
    pub const fn as_byte(self) -> u8 {
        match self {
            TurboEnable::Close => 0,
            TurboEnable::Press => 1,
            TurboEnable::Click => 2,
        }
    }

    /// 从字节构造;非 0/1/2 返回 `None`。
    pub const fn from_byte(value: u8) -> Option<Self> {
        match value {
            0 => Some(TurboEnable::Close),
            1 => Some(TurboEnable::Press),
            2 => Some(TurboEnable::Click),
            _ => None,
        }
    }
}

/// 一个键表行的结构化视图:(target, turboEnable, turboFreq) 三字节组。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyRow {
    pub target: KeyTarget,
    pub turbo_enable: TurboEnable,
    pub turbo_freq: u8,
}

impl KeyRow {
    /// 连发是否激活:freq > 0 **且** enable > 0(spec 措辞;enable 关或
    /// freq 0 都不算)。
    pub fn is_turbo_active(&self) -> bool {
        self.turbo_enable != TurboEnable::Close && self.turbo_freq > 0
    }
}

/// 键表区编解码错误:布局越界或畸形字节,结构化携带位置与原始值,
/// 宁可报错也不猜语义。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyTableError {
    /// blob 短于键表区末尾(len = 实际字节数)。
    BlobTooShort { len: usize },
    /// target 字节不在已文档语义内(33..=253;键 id、0x20、0xFE、0xFF
    /// 之外),key = 行(键)id,target = 原始字节。
    UnknownTarget { key: KeyId, target: u8 },
    /// turboEnable 字节不是 0/1/2。
    InvalidTurboEnable { key: KeyId, value: u8 },
}

impl std::fmt::Display for KeyTableError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            KeyTableError::BlobTooShort { len } => write!(
                f,
                "blob 只有 {len} 字节,短于键表区末尾 {KEY_TABLE_END}(偏移 {KEY_TABLE_OFFSET} 起 {KEY_TABLE_LEN} 字节)"
            ),
            KeyTableError::UnknownTarget { key, target } => write!(
                f,
                "键 {}(id {})的 target 字节 0x{target:02x} 不在已文档语义内(键 id/0x20 宏/0xFE 键鼠/0xFF 本体)",
                key.name(),
                key.index()
            ),
            KeyTableError::InvalidTurboEnable { key, value } => write!(
                f,
                "键 {}(id {})的 turboEnable 字节 {value} 不是 0/1/2",
                key.name(),
                key.index()
            ),
        }
    }
}

impl std::error::Error for KeyTableError {}

/// 790B config blob 键表区的结构化视图:持有整份 blob,编辑只改目标行
/// 的 3 字节,其余字节([`Self::into_blob`] 时)逐字节保留。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyTable {
    blob: Vec<u8>,
}

impl KeyTable {
    /// 解析 blob 的键表区。blob 至少要覆盖键表区(≥ 109 字节;790B
    /// v3.0 与 840B v3.1 都满足),行字节畸形返回结构化错误。
    pub fn parse(blob: &[u8]) -> Result<Self, KeyTableError> {
        if blob.len() < KEY_TABLE_END {
            return Err(KeyTableError::BlobTooShort { len: blob.len() });
        }
        let table = Self {
            blob: blob.to_vec(),
        };
        // 全 32 行解码一遍,畸形字节在构造期就报错。
        for index in 0..KEY_COUNT {
            let key = KeyId::from_index(index as u8).expect("0..32 全部是合法键");
            table.decode_row(key)?;
        }
        Ok(table)
    }

    /// 一个键的结构化视图(从持有的 blob 现读)。
    pub fn row(&self, key: KeyId) -> KeyRow {
        self.decode_row(key).expect("parse 已校验全表,行必合法")
    }

    /// 行首字节的领域语义。0xFF 与自身 id 都是 identity;其余 0..=31
    /// 是重映射 target;0x20 宏、0xFE 键鼠;再往外是未文档字节。
    fn decode_target(key: KeyId, target: u8) -> Result<KeyTarget, KeyTableError> {
        match target {
            0xFF => Ok(KeyTarget::Identity),
            0x20 => Ok(KeyTarget::Macro),
            0xFE => Ok(KeyTarget::KeyboardMouse),
            _ if target == key.index() => Ok(KeyTarget::Identity),
            0..=31 => Ok(KeyTarget::Remap(
                KeyId::from_index(target).expect("0..=31 必能构造 KeyId"),
            )),
            _ => Err(KeyTableError::UnknownTarget { key, target }),
        }
    }

    fn decode_row(&self, key: KeyId) -> Result<KeyRow, KeyTableError> {
        let o = KEY_TABLE_OFFSET + key.index() as usize * 3;
        let (target, enable, freq) = (self.blob[o], self.blob[o + 1], self.blob[o + 2]);
        Ok(KeyRow {
            target: Self::decode_target(key, target)?,
            turbo_enable: TurboEnable::from_byte(enable)
                .ok_or(KeyTableError::InvalidTurboEnable { key, value: enable })?,
            turbo_freq: freq,
        })
    }

    /// 行首字节偏移。
    fn row_offset(key: KeyId) -> usize {
        KEY_TABLE_OFFSET + key.index() as usize * 3
    }

    /// 编辑一个键的 target:只写行首字节,turbo 两字节原样保留。
    ///
    /// 规范化(照参考实现 `GamepadConfig.bytes` 的编码分支):identity
    /// 写 `0xFF`;`Remap(自身)` 与 identity 语义相同,同样写 `0xFF`。
    /// 宏 `0x20`、键鼠 `0xFE`。
    pub fn set_target(&mut self, key: KeyId, target: KeyTarget) {
        let byte = match target {
            KeyTarget::Identity => 0xFF,
            KeyTarget::Remap(to) if to == key => 0xFF, // 重映射到自身 = 本体
            KeyTarget::Remap(to) => to.index(),
            KeyTarget::Macro => 0x20,
            KeyTarget::KeyboardMouse => 0xFE,
        };
        self.blob[Self::row_offset(key)] = byte;
    }

    /// 编辑一个键的连发:只写行内 turbo 两字节(enable、freq)。
    ///
    /// 一个例外照参考实现的编码:给 **0xFF 形式的 identity 行**开连发时,
    /// 行首字节同时改写为**自身 id**——参考实现把连发编码为
    /// `.turbo(自身)`,`0xFF + freq>0` 在其解码里语义是 turbo(none)。
    /// 关闭连发保留 frequency 字节(参考实现 `.close` 分支同样保留)。
    pub fn set_turbo(&mut self, key: KeyId, enable: TurboEnable, freq: u8) {
        let o = Self::row_offset(key);
        if enable != TurboEnable::Close && freq > 0 && self.blob[o] == 0xFF {
            self.blob[o] = key.index();
        }
        self.blob[o + 1] = enable.as_byte();
        self.blob[o + 2] = freq;
    }

    /// 序列化回 config blob:除被编辑的行外逐字节保留(含未建模区)。
    pub fn to_blob(&self) -> Vec<u8> {
        self.blob.clone()
    }
}
