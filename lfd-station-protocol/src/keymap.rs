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
