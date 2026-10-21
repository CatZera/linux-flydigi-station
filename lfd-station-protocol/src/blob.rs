//! config(790 B)/ LED(500 B)blob 的分包(parcel)传输编解码。
//!
//! 事实来源:笔记 06 与 mac 项目 `Replies.swift` 的 `DInputReply.blobParcel`
//! (真机验证):blob 以 10 字节 parcel 传输,读 = 一条命令、应答流回
//! 全部 parcel;每条 parcel 应答混在 0x04 输入流里,判据是 byte 15 的
//! 命令回显,序号在 `r[3]`,10 字节数据在 `r[5..14]`。

use std::collections::BTreeMap;
use std::fmt;

use crate::command::{
    CMD_WRITE_CONFIG_DATA, CMD_WRITE_CONFIG_START, ECHO_OFFSET, SPECIFY_CONFIG_ID, is_input_report,
};

/// parcel 载荷长度(字节)。
pub const PARCEL_PAYLOAD_LEN: usize = 10;

/// 读 config blob 命令(`05 EB <cfgId>`;应答回显 235)。
pub const CMD_READ_CONFIG_BLOB: u8 = 235;

/// 读 LED blob 命令(`05 E5 <cfgId>`;应答回显 229)。
pub const CMD_READ_LED_BLOB: u8 = 229;

/// config blob v3.0(790 B)的 parcel 数。头部 packageCount 字节写 77
/// 是固件笔误(实际传 79),故包数按 protoVersion 特判,不信该字节。
pub const CONFIG_PARCELS_V30: usize = 79;

/// config blob v3.1(840 B)的 parcel 数。本固件未见,但 SS4 SDK 存在
/// 该布局(笔记 08 #12),读路径按头处理。
pub const CONFIG_PARCELS_V31: usize = 84;

/// LED blob(V2.0)长度。与工单 10 的 LED 域模型共用同一常量,单一事实来源。
pub use crate::led::LED_BLOB_LEN;

/// LED blob 的 parcel 数(500 B ÷ 10 B)。
pub const LED_BLOB_PARCELS: usize = LED_BLOB_LEN / PARCEL_PAYLOAD_LEN;

/// 从首 parcel 的 10 字节数据(即 blob 头 blob[0..10])推导 config 包数。
///
/// 口径照抄 SS4 `ReadMappingConfigCommandXInput`:protoVersion
/// (LE, blob[0..2])`00 03` = v3.0 → 79;`01 03` = v3.1 → 84;
/// 其余版本退回 packageCount 字节(blob[2])。
pub fn config_parcel_count(first_parcel_data: &[u8; PARCEL_PAYLOAD_LEN]) -> usize {
    match (first_parcel_data[0], first_parcel_data[1]) {
        (0, 3) => CONFIG_PARCELS_V30,
        (1, 3) => CONFIG_PARCELS_V31,
        _ => first_parcel_data[2] as usize,
    }
}

// ---------------------------------------------------------------------------
// 写路径帧编码(工单 12):`05 EA` start + `05 22` data。
// ---------------------------------------------------------------------------

/// config blob 内 dataVersion(随机 id)字段的偏移(占 2 字节,
/// 225..226;笔记 06 §3.2/§3.3)。保存到 flash 时固件会改写这两字节,
/// 比较/diff 必须忽略之。
pub const CONFIG_DATA_VERSION_OFFSET: usize = 225;

/// 编码 config 整写 start 帧:`05 EA <N> A0 <cfgId>` 零填充至 14 字节。
///
/// **参数序与 LED 写相反**(笔记 06 §4):LED start 是 `05 E7 <cfgId> <N>`,
/// config start 是 parcel 数 `N` 在前、`A0` 标记随后、`cfgId` 在第 5 字节。
/// `N` 是即将发送的 parcel 总数,按 blob 长度推导(790 → 79、840 → 84),
/// 不写死。ack 为写应答族(`r[15]∈{234,231,51}`、头包 `r[3]==0xFF`)。
pub fn encode_config_write_start(
    parcel_count: u8,
    cfg_id: u8,
) -> [u8; crate::command::PARCEL_FRAME_LEN] {
    let mut frame = [0u8; crate::command::PARCEL_FRAME_LEN];
    frame[0] = crate::command::CMD_REPORT_ID;
    frame[1] = CMD_WRITE_CONFIG_START;
    frame[2] = parcel_count;
    frame[3] = SPECIFY_CONFIG_ID;
    frame[4] = cfg_id;
    frame
}

/// 编码 config 整写的一个数据 parcel 帧:`05 22 <10 B> A0 <idx>`。
///
/// 与 LED 的 [`crate::led::encode_led_parcel`] 同构(数据在
/// `frame[2..12]`、A0 标记 `frame[12]`、发送侧 **0-based** 序号
/// `frame[13]`),仅命令字节不同(`22` vs `33`);ack 侧序号 1-based。
pub fn encode_config_parcel(
    index: u8,
    data: &[u8; PARCEL_PAYLOAD_LEN],
) -> [u8; crate::command::PARCEL_FRAME_LEN] {
    let mut frame = [0u8; crate::command::PARCEL_FRAME_LEN];
    frame[0] = crate::command::CMD_REPORT_ID;
    frame[1] = CMD_WRITE_CONFIG_DATA;
    frame[2..12].copy_from_slice(data);
    frame[12] = SPECIFY_CONFIG_ID;
    frame[13] = index;
    frame
}

/// parcel 应答里序号所在的偏移(0 起,report id 计为 0)。
pub const PARCEL_INDEX_OFFSET: usize = 3;

/// parcel 应答里 10 字节数据的起始偏移(数据占 `r[5..14]`)。
pub const PARCEL_DATA_OFFSET: usize = 5;

/// 一条 parcel 应答解码结果:序号 + 10 字节数据。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlobParcel {
    /// parcel 序号(`r[3]`)。0-based 与 1-based 两种口径在材料间并存
    /// (写 ack 实测 1-based;mac 读路径按原样使用),读侧不假设口径,
    /// 组装只要求序号连续覆盖(见 [`ParcelAssembler`](self::ParcelAssembler))。
    pub index: u8,
    /// 10 字节 blob 片段(`r[5..14]`)。
    pub data: [u8; PARCEL_PAYLOAD_LEN],
}

/// 解码一条 blob 读应答(parcel)。`echo` 是所等读命令(235 = config、
/// 229 = LED);回显不符或帧形态不对时返回 `None`。
pub fn parse_blob_parcel(reply: &[u8], echo: u8) -> Option<BlobParcel> {
    if !is_input_report(reply) || reply[ECHO_OFFSET] != echo {
        return None;
    }
    let mut data = [0u8; PARCEL_PAYLOAD_LEN];
    data.copy_from_slice(&reply[PARCEL_DATA_OFFSET..PARCEL_DATA_OFFSET + PARCEL_PAYLOAD_LEN]);
    Some(BlobParcel {
        index: reply[PARCEL_INDEX_OFFSET],
        data,
    })
}

/// 同序号收到内容不同的两个 parcel:数据流自相矛盾,宁可报错也不任选。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParcelConflict {
    /// 冲突的 parcel 序号。
    pub index: u8,
    /// 先收到的数据。
    pub existing: [u8; PARCEL_PAYLOAD_LEN],
    /// 后收到的数据。
    pub received: [u8; PARCEL_PAYLOAD_LEN],
}

impl fmt::Display for ParcelConflict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "parcel {} 重复且数据不一致:先 {:02x?} 后 {:02x?}",
            self.index, self.existing, self.received
        )
    }
}

impl std::error::Error for ParcelConflict {}

/// parcel 组装器:按序号收集乱序到达的 parcel,拼回完整 blob。
///
/// 完整性判据是"恰好 `expected` 个**连续**序号"(跨度 = 个数),不假设
/// 0-based 还是 1-based——两种口径在材料间并存(见 [`BlobParcel::index`]),
/// 连续覆盖对两种口径同样成立。同序号重复数据一致时去重(尾随 parcel
/// 陷阱的读内侧防护),不一致时报 [`ParcelConflict`]。
#[derive(Debug, Default)]
pub struct ParcelAssembler {
    parcels: BTreeMap<u8, [u8; PARCEL_PAYLOAD_LEN]>,
}

impl ParcelAssembler {
    pub fn new() -> Self {
        Self::default()
    }

    /// 记录一个 parcel。返回 `Err` 表示同序号数据冲突。
    pub fn add(&mut self, parcel: BlobParcel) -> Result<(), ParcelConflict> {
        match self.parcels.entry(parcel.index) {
            std::collections::btree_map::Entry::Vacant(slot) => {
                slot.insert(parcel.data);
            }
            std::collections::btree_map::Entry::Occupied(slot) => {
                if *slot.get() != parcel.data {
                    return Err(ParcelConflict {
                        index: parcel.index,
                        existing: *slot.get(),
                        received: parcel.data,
                    });
                }
            }
        }
        Ok(())
    }

    /// 已收到的不同序号个数。
    pub fn len(&self) -> usize {
        self.parcels.len()
    }

    /// 是否一个 parcel 都没收到。
    pub fn is_empty(&self) -> bool {
        self.parcels.is_empty()
    }

    /// 目前最小的序号(首 parcel 候选,携带 blob 头,用于推导包数)。
    pub fn min_index(&self) -> Option<u8> {
        self.parcels.keys().copied().next()
    }

    /// 从已收 parcel 推导 config 包数;尚不可知时返回 `None`。
    ///
    /// 0 号 parcel 的数据在任何口径下都是 blob 头,是**权威**来源
    /// (完整 [`config_parcel_count`] 规则,含未知版本退回 packageCount)。
    /// 0 号未到而 1 号已在时,仅当 1 号数据长得像 v3 头(`00 03`/`01 03`)
    /// 才给**临时**包数 79/84——此时流可能是 1-based(笔记 06 §4)或
    /// 0-based 但 0 号还在路上(乱序);临时值只会是 79/84,不可能把
    /// 短前缀误判成完整,0 号真到达后下一轮推导自动升级为权威值。
    pub fn expected_config_parcels(&self) -> Option<usize> {
        if let Some(header) = self.parcels.get(&0) {
            return Some(config_parcel_count(header));
        }
        let candidate = self.parcels.get(&1)?;
        match (candidate[0], candidate[1]) {
            (0, 3) => Some(CONFIG_PARCELS_V30),
            (1, 3) => Some(CONFIG_PARCELS_V31),
            _ => None,
        }
    }

    /// 是否恰好覆盖 `expected` 个连续序号。
    pub fn is_complete(&self, expected: usize) -> bool {
        self.assemble(expected).is_some()
    }

    /// 完整时按序号升序拼出 blob 字节;不完整返回 `None`。
    pub fn assemble(&self, expected: usize) -> Option<Vec<u8>> {
        if expected == 0 || self.parcels.len() != expected {
            return None;
        }
        let min = self.min_index()?;
        let max = *self.parcels.keys().next_back()?;
        if usize::from(max) - usize::from(min) + 1 != expected {
            return None; // 序号有洞:缺包
        }
        let mut blob = Vec::with_capacity(expected * PARCEL_PAYLOAD_LEN);
        for data in self.parcels.values() {
            blob.extend_from_slice(data);
        }
        Some(blob)
    }
}
