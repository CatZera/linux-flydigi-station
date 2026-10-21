//! blob 分块写的共用传输循环(工单 10 LED / 工单 12 config)。
//!
//! 协议事实:start 命令 → 头包 ack(`r[3]==0xFF`,回显属写应答族
//! `{234,231,51}`)→ 逐 parcel 数据命令,每块跟一条写应答族 ack。
//!
//! **ack 纪律(2026-10-21 实机修订)**:与参考实现(FlydigiKit
//! DeviceSession.writeBlob)一致——每块只等"任意一条写应答族 ack",
//! **不校验序号**;超时视为丢 ack、计数后继续,不终止。实机观测:
//! config 写第 5 块时设备回 ack 0x04(滞后一位),属合法行为;此前
//! 的"逐块 1-based 严格核对、乱序即终止"会在真机上误杀合法写入。
//! 非 ack 的应答(解析不出写应答族)仍报错——那是真异常。
//!
//! 返回 `(acks, parcels)`:收到 ack 的块数 / 发送的块数,由调用方
//! 汇报;acks < parcels 时建议调用方提示 dump 校验。

use std::io;

use apex4_protocol::command::PARCEL_FRAME_LEN;
use apex4_protocol::command::parse_led_write_ack;

use crate::transport::CommandTransport;

/// 发送一次完整的分块写:start 帧等头包 ack(必须 0xFF),随后逐个
/// 数据帧发送,每块等一条写应答族 ack(不核序号,超时计丢继续)。
///
/// `start` 是已编码的 start 帧;`parcels` 是已编码的数据帧(发送顺序);
/// `label` 进错误文案(如 "LED 写"/"config 写")。
#[allow(clippy::type_complexity)]
pub fn write_blob_parcels(
    transport: &mut dyn CommandTransport,
    label: &str,
    start: [u8; PARCEL_FRAME_LEN],
    parcels: impl IntoIterator<Item = [u8; PARCEL_FRAME_LEN]>,
) -> io::Result<(usize, usize)> {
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

    // 逐 parcel 发送:等任意写应答族 ack(序号可能滞后/重复),超时计丢继续
    let mut acks = 0usize;
    let mut total = 0usize;
    for frame in parcels {
        total += 1;
        match transport.transact(&frame) {
            Ok(reply) => {
                if parse_led_write_ack(&reply).is_none() {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!(
                            "{label}第 {total} 块的应答不是写 ack(回显 {:02x?})",
                            reply.get(15),
                        ),
                    ));
                }
                acks += 1;
            }
            Err(e) if e.kind() == io::ErrorKind::TimedOut => {
                // 丢 ack:按参考纪律继续(设备可能未逐块回 ack)
            }
            Err(e) => return Err(e),
        }
    }
    Ok((acks, total))
}
