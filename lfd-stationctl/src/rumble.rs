//! `lfd-stationctl rumble` 子命令:左右马达按给定强度震一下,确认链路与马达健康。
//!
//! 命令 `05 0F <L> <R>`(各 0..=255,双电机独立可控,参考实现已验证)。
//! 0x0F 不在 byte-15 回显集合里,参考实现当 fire-and-forget(legacy.py
//! L155–L157),全程走 [`CommandTransport::send`](crate::transport::CommandTransport::send)
//! 只写不等应答。
//!
//! "震一下"的收尾:发一条强度 00 00 的停震帧。XInput 变体有显式停震
//! `A5 12 00 00`(mac protocol.md §3 L57),DInput 按同构默认 `[0, 0]`
//! 即停;若固件本就自动停震,该帧无害(零强度)——停震行为实机待验
//! (docs/verified.md)。

use std::io;
use std::time::Duration;

use lfd_station_protocol::command::{CMD_HAPTIC, encode_command_frame};

use crate::transport::CommandTransport;

/// 默认震动持续时间:够手感到、不吵。
pub const RUMBLE_PULSE: Duration = Duration::from_millis(500);

/// 执行震动测试:启动帧 → 保持 `pulse` → 停震帧,返回用户可读结果。
///
/// `pulse` 由调用方注入(CLI 传 [`RUMBLE_PULSE`],测试传
/// [`Duration::ZERO`] 不真等)。
pub fn run_rumble(
    transport: &mut dyn CommandTransport,
    left: u8,
    right: u8,
    pulse: Duration,
) -> io::Result<String> {
    transport.send(&encode_command_frame(CMD_HAPTIC, &[left, right]))?;
    std::thread::sleep(pulse);
    transport.send(&encode_command_frame(CMD_HAPTIC, &[0, 0]))?;
    Ok(format!(
        "震动测试完成:左马达 {left} / 右马达 {right},已发送停震(00 00)"
    ))
}
