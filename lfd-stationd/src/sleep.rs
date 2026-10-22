//! 睡眠时间设置执行核(MVP 工单 09 引入,M4-4 工单 04 自 lfd-stationctl
//! 移入):查询/设置手柄自动睡眠时间(F2 族)。
//!
//! 材料对 `05 F2 02`/`05 F2 03` 的分工说法不一(笔记 08 #9:同一对子命令
//! 至少三种用法)。默认按证据最厚的方向:sleep 读 = `05 F2 03`、写 =
//! `05 F2 02 <t>`——两处独立出处且一处标 "set verified"(mac protocol.md
//! §3 L54、SS4 分析 §4.2 L138)。status bar 用法材料冲突,不实装,实机
//! 裁决(docs/verified.md U7)。
//!
//! M4-4 工单 04 裁决:文档把同一对字节同时标为"手柄睡眠"(Space
//! Station General›Controller›Sleep UI,set verified)与"屏幕睡眠"
//! (SS4/MP 把 XInput `A5 30 04/05` 屏幕睡眠行映射到同一对 DInput 字节)
//! ——DInput 只有一对字节,不可能承载两个设置,按**同一设置**处理
//! (手柄整体休眠,屏幕随之);CLI 不另设 `screen sleep`,面板的屏幕
//! 设置卡经 socket 走同一执行核(docs/verified.md U6 待实机确认)。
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
