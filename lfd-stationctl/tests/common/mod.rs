//! lfd-stationctl 接缝测试的公共假件应答样本。
//!
//! 分块写 ack 的帧形态被 led 与 config 的写路径测试共用:echo 在
//! `r[15]`、1-based parcel 序号在 `r[3]`、头包 ack 为 `0xFF`
//! (笔记 06 §4;LED 实测 ack 全回 231,config 实测落在写应答族
//! `{234, 231, 51}`)。只共享帧构造,断言仍留在各测试文件里。

#![allow(dead_code)]

/// 一条分块写 ack:echo 与序号可注入(`r[15]=echo`、`r[3]=序号`,
/// 头包用 `0xFF`)。
pub fn write_ack(echo: u8, index: u8) -> Vec<u8> {
    let mut reply = [0u8; 32];
    reply[0] = 0x04;
    reply[15] = echo;
    reply[3] = index;
    reply.to_vec()
}

/// 一次完整写事务的 ack 流:头包 `0xFF` + `1..=count`(1-based)。
pub fn write_acks(echo: u8, count: usize) -> Vec<Vec<u8>> {
    std::iter::once(write_ack(echo, 0xff))
        .chain((1..=count as u8).map(|i| write_ack(echo, i)))
        .collect()
}
