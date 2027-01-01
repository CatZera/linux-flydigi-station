//! config(790 B)blob 的槽位标题与激活槽命令:profile 域模型与编解码。
//!
//! 事实来源:mac 项目 `docs/protocol.md` §3 命令表(Current config slot /
//! Switch active config 行)、§5 布局表 `770..789 20 title, UTF-16LE`,
//! 笔记 06 §3.2/§4(同一逐字表,在 Apex 4 出厂 profile 上验证):
//!
//! - **标题**:config blob offset 770..789(20 字节)UTF-16LE,即至多
//!   10 个 UCS-2 码元,尾部零填充(参考实现 FlydigiKit
//!   `GamepadConfig` 的 title 读写)。增补平面字符(emoji 等)是一对
//!   码元,占 2 个名额。
//! - **切换激活槽**:DInput `05 50 05 <slot>`(Apex 4 fw 6.8.3.6 实机抓包
//!   证实 DInput 下无任何应答帧,fire-and-forget,同 `FlydigiKit/DeviceSession.swift:235`)。
//! - **当前槽查询**:DInput `05 EB A0` → `04 FF F0 AA AC <slot> A0 <ns_slot> ...`
//!   (`r[3]=0xAA, r[4]=0xAC, r[5]=slot`, `r[15]=0x00`;实机抓包证实 SS4 反编译形态为真)。
//!   **游标语义:仅在一连串槽读之前可信**——`EB A0` 报告的是"最后
//!   读的槽",读过任何槽之后它不再等于用户激活的槽(枚举 profile 后必须
//!   先用 `05 EB <slot>` 将游标定位回目标槽,再重发 `05 50 05 <slot>`)。
//!
//! 槽位编号:0..=3 = 手柄档,4..=7 = Nintendo Switch 模式档(笔记 06
//! §2),共 8 槽,槽号 > 7 一律前置拒绝。
//!
//! 编辑纪律照 keymap/macros 模块:持整份 blob,写标题只重写 770..789
//! 这 20 字节,其余字节逐字节保留。

use crate::blob::CMD_READ_CONFIG_BLOB;
use crate::command::{
    CMD_FLASH, COMMAND_FRAME_LEN, FLASH_SUB_ACTIVATE, SPECIFY_CONFIG_ID, encode_command_frame,
    is_payload_echo,
};

/// 标题区在 config blob 内的起始偏移。
pub const TITLE_OFFSET: usize = 770;

/// 标题区长度(20 字节)。
pub const TITLE_LEN: usize = 20;

/// 标题区结束偏移(不含)。
pub const TITLE_END: usize = TITLE_OFFSET + TITLE_LEN;

/// 槽号上限:0..=3 = 手柄档、4..=7 = Nintendo Switch 模式档(笔记 06
/// §2),共 8 槽;槽号 > 7 的命令一律前置拒绝。
pub const MAX_SLOT: u8 = 7;

/// 槽位标题至多的 UCS-2 码元数(20 字节 ÷ 2)。
pub const TITLE_MAX_CODE_UNITS: usize = TITLE_LEN / 2;

/// profile 域的前置拒绝错误:改任何字节、发任何帧之前就报人话错误,
/// 调用方(CLI)在展示层原样透出。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProfileError {
    /// blob 短于标题区末尾 790(len = 实际字节数),没有 profile 视角。
    BlobTooShort { len: usize },
    /// 槽号 > [`MAX_SLOT`](只有 0..=3 手柄档 + 4..=7 NS 档)。
    SlotOutOfRange { slot: u8 },
    /// 标题超过 10 个 UCS-2 码元(wire 上 20 字节装不下;不静默截断)。
    TitleTooLong {
        /// 实际码元数(增补平面字符按 2 计)。
        code_units: usize,
        /// 上限([`TITLE_MAX_CODE_UNITS`])。
        max: usize,
    },
}

impl std::fmt::Display for ProfileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ProfileError::BlobTooShort { len } => write!(
                f,
                "blob 只有 {len} 字节,短于标题区末尾 {TITLE_END}(偏移 {TITLE_OFFSET} 起 {TITLE_LEN} 字节)"
            ),
            ProfileError::SlotOutOfRange { slot } => {
                write!(f, "槽号 {slot} 超出范围(手柄只有 0–3 手柄档与 4–7 NS 档)")
            }
            ProfileError::TitleTooLong { code_units, max } => write!(
                f,
                "标题占了 {code_units} 个 UCS-2 码元,超过上限 {max}(emoji 等增补平面字符每个占 2 个)"
            ),
        }
    }
}

impl std::error::Error for ProfileError {}

/// 槽位标题(offset 770..789,UTF-16LE,≤10 码元)的编解码。
pub struct ProfileTitle;

impl ProfileTitle {
    /// 从 config blob 解码标题:读 770..789 的 10 个 UTF-16LE 码元,
    /// 剥掉尾部零填充。
    ///
    /// 返回 `None` 的情况(blob 短于 790、码元里含孤立代理对)宁可
    /// 拒绝也不猜语义;空标题(全零)是合法的空字符串。
    pub fn decode(blob: &[u8]) -> Option<String> {
        if blob.len() < TITLE_END {
            return None;
        }
        let units: Vec<u16> = blob[TITLE_OFFSET..TITLE_END]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&pair| u16::from_le_bytes(pair))
            .take_while(|&unit| unit != 0 && unit != 0xFFFF)
            .collect();
        String::from_utf16(&units).ok()
    }

    /// 把名字编码成 20 字节 UTF-16LE(尾部零填充)。
    ///
    /// 拒绝(改任何字节之前):超过 [`TITLE_MAX_CODE_UNITS`] 个 UCS-2
    /// 码元。**孤立代理对不可能出现在这里**——入参是 `&str`,UTF-8 的
    /// 有效性由类型保证,`encode_utf16` 对增补平面字符产出成对的代理
    /// 码元;畸形 UTF-16 只可能来自 blob 侧,由 [`Self::decode`] 返回
    /// `None` 拒绝。
    pub fn encode(name: &str) -> Result<[u8; TITLE_LEN], ProfileError> {
        let units: Vec<u16> = name.encode_utf16().collect();
        if units.len() > TITLE_MAX_CODE_UNITS {
            return Err(ProfileError::TitleTooLong {
                code_units: units.len(),
                max: TITLE_MAX_CODE_UNITS,
            });
        }
        let mut title = [0u8; TITLE_LEN];
        for (slot, unit) in title.as_chunks_mut::<2>().0.iter_mut().zip(&units) {
            *slot = unit.to_le_bytes();
        }
        Ok(title)
    }
}

/// 790B config blob 的 profile 视角:持整份 blob,标题读写只动
/// 770..789 这 20 字节,其余字节逐字节保留(照 [`crate::keymap`]/
/// [`crate::macros`] 模块的纪律)。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileBlob {
    blob: Vec<u8>,
}

impl ProfileBlob {
    /// 构造 profile 视角。blob 至少要覆盖标题区(≥ 790 字节),短了
    /// 在构造期就报结构化错误。
    pub fn parse(blob: &[u8]) -> Result<Self, ProfileError> {
        if blob.len() < TITLE_END {
            return Err(ProfileError::BlobTooShort { len: blob.len() });
        }
        Ok(Self {
            blob: blob.to_vec(),
        })
    }

    /// 读标题(语义同 [`ProfileTitle::decode`];畸形 UTF-16 返回 `None`)。
    pub fn read_title(&self) -> Option<String> {
        ProfileTitle::decode(&self.blob)
    }

    /// 写标题:先整段编码校验(超长在改动任何字节之前拒绝),再把
    /// 20 字节拷进 770..789,其余字节不动。
    pub fn write_title(&mut self, name: &str) -> Result<(), ProfileError> {
        let title = ProfileTitle::encode(name)?;
        self.blob[TITLE_OFFSET..TITLE_OFFSET + TITLE_LEN].copy_from_slice(&title);
        Ok(())
    }

    /// 序列化回 config blob:标题区外字节逐字节保留(含未建模区)。
    pub fn to_blob(&self) -> Vec<u8> {
        self.blob.clone()
    }
}

// ---------------------------------------------------------------------------
// 激活槽切换/查询命令(DInput 05 系,protocol.md §3 命令表)。
// ---------------------------------------------------------------------------

/// 当前槽查询(`05 EB A0`)应答的 payload 回显前缀(`r[3]=0xAA, r[4]=0xAC`,
/// 实机抓包 `04 ff f0 aa ac <slot> a0 <ns_slot> ...`, `r[15]=0x00`)。
pub const ACTIVE_SLOT_ECHO: [u8; 2] = [0xAA, 0xAC];

/// 激活命令 ack 的 payload 回显前缀(仅保留协议判别参考;真机实测 DInput
/// 下 `05 50 05` 为 fire-and-forget,无任何应答帧)。
pub const SWITCH_ACK_ECHO: [u8; 2] = [CMD_FLASH, FLASH_SUB_ACTIVATE];

/// 编码切换激活槽帧:`05 50 05 <slot>` 零填充至 12 字节。
///
/// 槽号 > [`MAX_SLOT`] 前置拒绝(人话错误,不发任何帧)。ack 判别见
/// [`is_switch_ack`],回显前缀 [`SWITCH_ACK_ECHO`]。
pub fn encode_switch_slot(slot: u8) -> Result<[u8; COMMAND_FRAME_LEN], ProfileError> {
    if slot > MAX_SLOT {
        return Err(ProfileError::SlotOutOfRange { slot });
    }
    Ok(encode_command_frame(CMD_FLASH, &[FLASH_SUB_ACTIVATE, slot]))
}

/// 一帧输入流数据是否为 `05 50 05`(切换激活槽)的 ack。
///
/// flash 族应答不走 byte-15 回显,payload 回显对齐在偏移 3(同 F2 族
/// 的机制,见 [`crate::command::is_payload_echo`]):`r[3]=50 r[4]=05`。
/// 与 byte-15 判别一样是协议固有的模糊匹配,甄别靠等待期限内的顺序
/// 与调用方语义。
pub fn is_switch_ack(reply: &[u8]) -> bool {
    is_payload_echo(reply, &SWITCH_ACK_ECHO)
}

/// 编码当前槽查询帧:`05 EB A0` 零填充至 12 字节。
///
/// 即 config 读命令(`05 EB <cfgId>`)带上 `A0` 标记当 cfgId 的特殊
/// 形态。应答解析见 [`parse_active_slot`]——**游标语义:仅在一连串
/// 槽读之前可信**。
pub fn encode_query_active() -> [u8; COMMAND_FRAME_LEN] {
    encode_command_frame(CMD_READ_CONFIG_BLOB, &[SPECIFY_CONFIG_ID])
}

/// 解码一条 `05 EB A0`(当前槽查询)应答,槽号取 `r[5]`。
///
/// 真机抓包形态(Apex 4 fw 6.8.3.6,SS4 反编译形态为真):
/// `04 ff f0 aa ac <slot> a0 <ns_slot> 00 ... <crc> 7f ...`,
/// 即 `r[3]=0xAA, r[4]=0xAC, r[5]=slot`(`r[15]=0x00`,不是 `0xEB`)。
/// 回显不符或非输入流帧返回 `None`。
///
/// **游标语义:仅在一连串槽读之前可信**——`EB A0` 报告的是"最后读
/// 的槽"而不是"用户激活的槽":读过任何槽(如枚举 8 槽列表)之后它
/// 指向最后读的那个。枚举 profile 后需定位回目标槽并重发 `05 50 05`
/// ([`encode_switch_slot`])。
pub fn parse_active_slot(reply: &[u8]) -> Option<u8> {
    if !is_payload_echo(reply, &ACTIVE_SLOT_ECHO) {
        return None;
    }
    Some(reply[5])
}
