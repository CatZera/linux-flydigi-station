//! config(790 B)/ LED(500 B)blob 的分包(parcel)传输编解码。
//!
//! 事实来源:笔记 06 与 mac 项目 `Replies.swift` 的 `DInputReply.blobParcel`
//! (真机验证):blob 以 10 字节 parcel 传输,读 = 一条命令、应答流回
//! 全部 parcel;每条 parcel 应答混在 0x04 输入流里,判据是 byte 15 的
//! 命令回显,序号在 `r[3]`,10 字节数据在 `r[5..14]`。

use crate::command::{ECHO_OFFSET, is_input_report};

/// parcel 载荷长度(字节)。
pub const PARCEL_PAYLOAD_LEN: usize = 10;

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
