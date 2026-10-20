//! `apex4ctl led` 子命令:构造灯效 blob 并分块写入(立即生效)。
//!
//! 逻辑只面向 [`CommandTransport`](crate::transport::CommandTransport)
//! 编写:测试注入假传输层断言写出的命令字节与 ack 核对,不依赖硬件。
//! 写入协议(笔记 06 §1/§2):start `05 E7 <cfgId> <N>` → 头包 ack
//! (`r[3]==0xFF`)→ 逐 parcel `05 33 <10 B> A0 <idx>` → 每 parcel 一个
//! ack,索引 **1-based** 在 `r[3]`。丢失/乱序的 ack 一律报错终止,
//! 不静默继续(重发语义未实测,宁可失败也不猜)。

use std::io;

use apex4_protocol::led::{
    LED_PARCEL_COUNT, LED_PARCEL_LEN, LedEffect, LedMode, encode_led_parcel,
    encode_led_write_start, parse_led_write_ack,
};

use crate::transport::CommandTransport;

/// 手柄配置槽 0..=3(cfgId 4..7 是 NS 模式 profile,属于 config 工单的
/// "Apply to NS mode" 语义,不在本命令暴露)。
pub const LED_SLOT_MAX: u8 = 3;

/// 一次 led 写请求:灯效 + 目标配置槽。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LedRequest {
    pub effect: LedEffect,
    /// 配置槽 0..=3;LED blob 与 profile 槽一一对应(笔记 06 §2)。
    pub slot: u8,
}

/// 执行 led 写入:分块发送 500B blob 并逐块核对 ack,返回渲染好的
/// 多行文本(调用方负责打印)。
///
/// 写入在 DInput 通道上立即生效(mac protocol.md §3:仅 XInput 有
/// "单独写 LED 被 ack 但被忽略"的 quirk,本通道不受影响)。
pub fn run_led(transport: &mut dyn CommandTransport, request: &LedRequest) -> io::Result<String> {
    if request.slot > LED_SLOT_MAX {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("配置槽必须在 0–{LED_SLOT_MAX},实际 {}", request.slot),
        ));
    }
    let blob = request
        .effect
        .to_blob()
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, format!("灯效参数不合法:{e}")))?;

    // start:05 E7 <cfgId> <N>,头包 ack 必须是 0xFF
    let reply = transport.transact(&encode_led_write_start(
        request.slot,
        LED_PARCEL_COUNT as u8,
    ))?;
    let ack = parse_led_write_ack(&reply).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("LED 写 start 的应答不是写 ack(回显 {:02x?})", reply.get(15),),
        )
    })?;
    if ack != 0xff {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("LED 写头包 ack 必须是 0xFF,实际 {ack:#04x}"),
        ));
    }

    // 逐 parcel 发送并核对 1-based ack 序号:丢失/乱序立即报错
    for (index, chunk) in blob.chunks_exact(LED_PARCEL_LEN).enumerate() {
        let mut data = [0u8; LED_PARCEL_LEN];
        data.copy_from_slice(chunk);
        let reply = transport.transact(&encode_led_parcel(index as u8, &data))?;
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
                    "LED 写第 {} 块的 ack 序号不符:期望 {expected}(1-based),实际 {ack:#04x}\
                     ——ack 丢失或乱序,写入终止",
                    index + 1
                ),
            ));
        }
    }

    Ok(format!(
        "灯效已写入槽 {}:{},速度 {},亮度 {}\n分块写完成:{}/{} 块,ack 序列核对通过(1-based,头包 0xFF),立即生效。\n注意:断电重启后本次设置会丢失;断电保持需要随后\"保存到 flash\"(05 50 03,由 config save 子命令提供,见 docs/verified.md)。",
        request.slot,
        effect_summary(&request.effect),
        request.effect.speed,
        request.effect.brightness,
        LED_PARCEL_COUNT,
        LED_PARCEL_COUNT,
    ))
}

/// 灯效摘要:模式名 + 颜色数(无颜色要求的模式只给模式名)。
fn effect_summary(effect: &LedEffect) -> String {
    let name = match effect.mode {
        LedMode::On => "常色",
        LedMode::Breath => "呼吸",
        LedMode::Gradient => "渐变",
        LedMode::Close => "关灯",
        LedMode::Default => "出厂灯效",
    };
    if effect.colors.is_empty() {
        name.to_string()
    } else {
        format!("{name} {} 色", effect.colors.len())
    }
}
