//! `apex4ctl config` 子命令:配置档(config blob + LED blob)的读路径
//! 与备份文件(dump)。
//!
//! 传输事实(笔记 06 §1/§4):读 = 一条命令换一串 parcel 应答——
//! config `05 EB <cfgId>`(790 B = 79 parcel)、LED `05 E5 <cfgId>`
//! (500 B = 50 parcel);判据 = byte 15 回显 + `r[3]` 序号,10 B 数据
//! 在 `r[5..14]`。
//!
//! 读期间三个已测陷阱的防护(笔记 06 §5、笔记 07 §8):
//! 1. 尾随 parcel:每次 blob 读收尾时等 30 ms 再排空输入队列
//!    ([`CommandTransport::drain_pending`])——保证下一次读开读时队列里
//!    没有上一次的同回显残留(参考实现"读前排空"的等价承担方式:
//!    真机应答只在本命令之后到达,收尾排空已覆盖间隔);
//! 2. LED 读后紧接同 id 的 config 读会返回上一次的 config——dump 的
//!    读序固定为 config 先、LED 后,避开该陷阱;
//! 3. 游标 ≠ 激活槽:读只按调用方指定的槽进行,不碰激活状态。

use std::io;
use std::time::Duration;

use apex4_protocol::blob::{
    CMD_READ_CONFIG_BLOB, CMD_READ_LED_BLOB, LED_BLOB_PARCELS, ParcelAssembler, parse_blob_parcel,
};
use apex4_protocol::command::encode_command_frame;

use crate::transport::CommandTransport;

/// 最后一个 parcel 到达后、再次排空输入队列前的等待窗口。
/// 尾随 parcel 在真机上滞后到达(笔记 07 §8 陷阱 1),参考实现同样
/// 等待 30 ms 后丢弃残留。
const TRAILING_PARCEL_WINDOW: Duration = Duration::from_millis(30);

/// 读 config blob:发一条 `05 EB <cfgId>`,收齐 parcel 流并拼装。
///
/// 包数按首 parcel 头推导(v3.0 → 79、v3.1 → 84、未知退回 packageCount),
/// 不写死;序号 0-based/1-based 两种口径都接受(连续覆盖即可)。
pub fn read_config_blob(transport: &mut dyn CommandTransport, cfg_id: u8) -> io::Result<Vec<u8>> {
    read_blob_stream(transport, CMD_READ_CONFIG_BLOB, cfg_id, None)
}

/// 读 LED blob:发一条 `05 E5 <cfgId>`,收齐 50 个 parcel(500 B)。
///
/// LED blob(V2.0)长度固定 500 B;V3.0 可变长布局未在 k2 上出现
/// (笔记 06 §2),按固定 50 包处理。
pub fn read_led_blob(transport: &mut dyn CommandTransport, cfg_id: u8) -> io::Result<Vec<u8>> {
    read_blob_stream(transport, CMD_READ_LED_BLOB, cfg_id, Some(LED_BLOB_PARCELS))
}

/// parcel 流读循环:`expected = None` 时(config)包数按首 parcel 头推导,
/// `Some(n)` 时(LED)包数固定。
fn read_blob_stream(
    transport: &mut dyn CommandTransport,
    cmd: u8,
    cfg_id: u8,
    fixed_expected: Option<usize>,
) -> io::Result<Vec<u8>> {
    // 一条命令换一串应答:首条经 transact,其余经 wait_reply。
    // 注意开读前不排空:真机上设备的应答只在本命令之后到达,排空动作
    // 由上一次读的收尾(最后 parcel 后等 30 ms 再排)承担,保证任何
    // 时刻开读,队列里都没有上一次的同回显残留 parcel。
    let first = transport.transact(&encode_command_frame(cmd, &[cfg_id]))?;
    let first = parse_blob_parcel(&first, cmd).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("命令 {cmd:#04x} 的应答不是 parcel 形态(回显或帧长不对)"),
        )
    })?;

    let mut asm = ParcelAssembler::new();
    asm.add(first).map_err(parcel_conflict_error)?;

    // 包数:LED 固定;config 每收一个 parcel 重推一次(0 号 parcel 到达
    // 前可能只有 1 号给的临时值,到达后自动升级为权威值)
    let mut expected = match fixed_expected {
        Some(fixed) => Some(fixed),
        None => asm.expected_config_parcels(),
    };
    loop {
        if let Some(exp) = expected {
            if asm.is_complete(exp) {
                break;
            }
            fail_if_overrun(&asm, exp)?;
        }
        let reply = transport.wait_reply(cmd)?;
        add_reply(&mut asm, &reply, cmd)?;
        if fixed_expected.is_none() {
            expected = asm.expected_config_parcels();
        }
    }
    let blob = asm
        .assemble(expected.expect("能判定完整就必有包数"))
        .expect("is_complete 之后 assemble 必然成功");

    // 陷阱 1 防护:真机上尾随 parcel 在最后应答后仍可能到一两条,
    // 等一个窗口再排空,免得污染下一次读
    std::thread::sleep(TRAILING_PARCEL_WINDOW);
    transport.drain_pending();

    Ok(blob)
}

/// 把一条 parcel 应答记入组装器;帧形态不对或序号冲突都是协议错误。
fn add_reply(asm: &mut ParcelAssembler, reply: &[u8], cmd: u8) -> io::Result<()> {
    let parcel = parse_blob_parcel(reply, cmd).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("命令 {cmd:#04x} 的应答不是 parcel 形态(回显或帧长不对)"),
        )
    })?;
    asm.add(parcel).map_err(parcel_conflict_error)
}

/// 序号覆盖已不可能收敛到 expected 个连续包时立刻报错,不等超时。
fn fail_if_overrun(asm: &ParcelAssembler, expected: usize) -> io::Result<()> {
    if asm.len() > expected {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "parcel 数超出预期 {expected}(收到 {} 个不同序号)",
                asm.len()
            ),
        ));
    }
    Ok(())
}

fn parcel_conflict_error(conflict: apex4_protocol::blob::ParcelConflict) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, conflict.to_string())
}
