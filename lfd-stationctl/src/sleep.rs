//! `lfd-stationctl sleep` 子命令:查询/设置手柄自动睡眠时间(F2 族)。
//!
//! 材料对 `05 F2 02`/`05 F2 03` 的分工说法不一(笔记 08 #9:同一对子命令
//! 至少三种用法)。默认按证据最厚的方向:sleep 读 = `05 F2 03`、写 =
//! `05 F2 02 <t>`——两处独立出处且一处标 "set verified"(mac protocol.md
//! §3 L54、SS4 分析 §4.2 L138)。status bar 用法材料冲突,不实装,实机裁决。
//!
//! 读写路径不同:读应答以**偏移 3 的 payload 回显**对齐(0xF2 不在
//! byte-15 回显集合),走 [`CommandTransport::transact_payload_echo`];
//! 写的应答形态(`r[4]=4`?)未实机确认,默认只写不等回显,不赌一个
//! 可能不存在的 ack(走 [`CommandTransport::send`])。两者都实机待验
//! (docs/verified.md)。

use std::io;

use lfd_station_protocol::command::{
    CMD_SLEEP_TIME, SLEEP_SUB_GET, SLEEP_SUB_SET, encode_command_frame, parse_sleep_time,
};

use crate::transport::CommandTransport;

/// 查询自动睡眠时间:发 `05 F2 03`,渲染返回值(单位按分钟展示,
/// 数值位置与单位均为推导,实机待验)。
pub fn run_sleep_get(transport: &mut dyn CommandTransport) -> io::Result<String> {
    let reply = transport.transact_payload_echo(
        &encode_command_frame(CMD_SLEEP_TIME, &[SLEEP_SUB_GET]),
        &[CMD_SLEEP_TIME, SLEEP_SUB_GET],
    )?;
    let minutes = parse_sleep_time(&reply).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "睡眠时间应答无法解析(payload 回显不是 F2 03 或帧形态不对)",
        )
    })?;
    Ok(format!("自动睡眠时间:{minutes} 分钟"))
}

/// 设置自动睡眠时间:发 `05 F2 02 <t>`,只写不等回显。
pub fn run_sleep_set(transport: &mut dyn CommandTransport, minutes: u8) -> io::Result<String> {
    transport.send(&encode_command_frame(
        CMD_SLEEP_TIME,
        &[SLEEP_SUB_SET, minutes],
    ))?;
    Ok(format!("已设置自动睡眠时间:{minutes} 分钟"))
}
