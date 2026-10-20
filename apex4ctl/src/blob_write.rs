//! blob 分块写的共用传输循环(工单 10 LED / 工单 12 config)。
//!
//! 协议事实(笔记 06 §1/§4):start 命令 → 头包 ack(`r[3]==0xFF`,
//! 回显属写应答族 `{234,231,51}`)→ 逐 parcel 数据命令 → 每 parcel
//! 一个 ack,DInput 的 ack 序号 **1-based** 在 `r[3]`。丢失/乱序的 ack
//! 一律报错终止,不静默继续(重发语义未实测,宁可失败也不猜)。
//!
//! 从 `led.rs` 提取共用(config 写与 LED 写共用同一套纪律,仅帧编码
//! 不同:`05 EA`/`05 22` vs `05 E7`/`05 33`)。错误文案带 `label`
//! ("LED 写"/"config 写")保持各命令的人话指代。

use std::io;

use apex4_protocol::command::PARCEL_FRAME_LEN;
use apex4_protocol::command::parse_led_write_ack;

use crate::transport::CommandTransport;

/// 发送一次完整的分块写:start 帧等头包 ack(必须 0xFF),随后逐个
/// 数据帧发送并核对 1-based ack 序号。任何一步不符立即报错终止。
///
/// `start` 是已编码的 start 帧;`parcels` 是已编码的数据帧(发送顺序);
/// `label` 进错误文案(如 "LED 写"/"config 写")。
pub fn write_blob_parcels(
    transport: &mut dyn CommandTransport,
    label: &str,
    start: [u8; PARCEL_FRAME_LEN],
    parcels: impl IntoIterator<Item = [u8; PARCEL_FRAME_LEN]>,
) -> io::Result<()> {
    // start:头包 ack 必须是 0xFF
    let reply = transport.transact(&start)?;
    let ack = parse_led_write_ack(&reply).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "{label} start 的应答不是写 ack(回显 {:02x?})",
                reply.get(15),
            ),
        )
    })?;
    if ack != 0xff {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{label}头包 ack 必须是 0xFF,实际 {ack:#04x}"),
        ));
    }

    // 逐 parcel 发送并核对 1-based ack 序号:丢失/乱序立即报错
    for (index, frame) in parcels.into_iter().enumerate() {
        let reply = transport.transact(&frame)?;
        let ack = parse_led_write_ack(&reply).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "第 {} 块的应答不是写 ack(回显 {:02x?})",
                    index + 1,
                    reply.get(15)
                ),
            )
        })?;
        let expected = index as u8 + 1;
        if ack != expected {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "{label}第 {} 块的 ack 序号不符:期望 {expected}(1-based),实际 {ack:#04x}\
                     ——ack 丢失或乱序,写入终止",
                    index + 1
                ),
            ));
        }
    }
    Ok(())
}
