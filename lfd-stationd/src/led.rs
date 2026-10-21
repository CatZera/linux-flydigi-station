//! LED 灯效写入的共享执行核(M4-3 自 CLI 移入):构造灯效 blob 并分块
//! 写入(立即生效)。
//!
//! 逻辑只面向 [`CommandTransport`](crate::transport::CommandTransport)
//! 编写:CLI 直连与守护进程 socket 命令共用同一执行路径,测试注入假
//! 传输层断言写出的命令字节与 ack 核对,不依赖硬件。写入协议
//! (笔记 06 §1/§2):start `05 E7 <cfgId> <N>` → 头包 ack(`r[3]==0xFF`)
//! → 逐 parcel `05 33 <10 B> A0 <idx>` → 每 parcel 一个 ack,索引
//! **1-based** 在 `r[3]`。丢失/乱序的 ack 一律报错终止,不静默继续
//! (重发语义未实测,宁可失败也不猜)。
//!
//! [`build_led_request`] 是"预设/颜色/选项 → 请求"的构造规则本体
//! (颜色数约束、rainbow 糖、`#RRGGBB` 解析),CLI 参数解析与 socket
//! JSON 请求共用,错误文案只有这一份。

use std::io;

use lfd_station_protocol::led::{
    DEFAULT_BRIGHTNESS, DEFAULT_SPEED, LED_PARCEL_COUNT, LED_PARCEL_LEN, LedEffect, LedMode, Rgb,
    encode_led_parcel, encode_led_write_start,
};

use crate::blob_write::write_blob_parcels;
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

/// 按预设构造 led 请求(CLI 参数与 socket JSON 共用的规则本体)。
///
/// `colors` 为空/颜色数不符/形态不对时返回与 CLI 相同的人话错误;
/// `speed`/`brightness` 超范围由 blob 编码在执行时兜底。槽范围不在
/// 这里校验([`run_led`] 兜底),CLI 侧的 `--slot` 提前校验保留原状。
pub fn build_led_request(
    preset: &str,
    colors: &[&str],
    speed: u8,
    brightness: u8,
    slot: u8,
) -> Result<LedRequest, String> {
    let (mode, colours): (LedMode, Vec<&str>) = match preset {
        // off/default:颜色数上限 0,跟在后面的颜色会由颜色数校验拒绝
        "off" => (LedMode::Close, colors.to_vec()),
        "default" => (LedMode::Default, colors.to_vec()),
        "rainbow" => {
            // 渐变 5 色的糖:红黄绿青蓝。布局规则与 gradient 完全一致,
            // 颜色是 UI 层选择,不涉及协议发明。
            if !colors.is_empty() {
                return Err("rainbow 不接受颜色参数(它自带 5 色)".to_string());
            }
            (
                LedMode::Gradient,
                vec!["#ff0000", "#ffff00", "#00ff00", "#00ffff", "#0000ff"],
            )
        }
        "on" | "breath" | "gradient" => {
            let mode = match preset {
                "on" => LedMode::On,
                "breath" => LedMode::Breath,
                _ => LedMode::Gradient,
            };
            (mode, colors.to_vec())
        }
        other => {
            return Err(format!(
                "未知预设:{other}(可选 on/breath/gradient/rainbow/off/default)"
            ));
        }
    };

    let (lo, hi) = mode.color_count_range();
    if lo == 0 && !colours.is_empty() {
        return Err(format!("{preset} 不接受颜色(实际 {} 个)", colours.len()));
    }
    if colours.len() < lo || colours.len() > hi {
        let expected = if lo == hi {
            format!("{preset} 需要 {lo} 个颜色")
        } else {
            format!("{preset} 需要 {lo}–{hi} 个颜色")
        };
        return Err(format!("{expected},实际 {}", colours.len()));
    }

    let colors = colours
        .iter()
        .map(|text| parse_rgb(text))
        .collect::<Result<Vec<_>, _>>()?;

    Ok(LedRequest {
        effect: LedEffect {
            mode,
            colors,
            speed,
            brightness,
        },
        slot,
    })
}

/// 解析 `#RRGGBB` / `RRGGBB`(大小写不限)到 0–100% 通道。
pub fn parse_rgb(text: &str) -> Result<Rgb, String> {
    let hex = text.strip_prefix('#').unwrap_or(text);
    if hex.len() != 6 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(format!(
            "颜色 {text:?} 无法解析:需要 #RRGGBB 形态(如 #ff0033)"
        ));
    }
    let channel = |slice: &str| u8::from_str_radix(slice, 16).expect("已校验十六进制");
    Ok(Rgb::from_rgb8(
        channel(&hex[0..2]),
        channel(&hex[2..4]),
        channel(&hex[4..6]),
    ))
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

    // 分块写:start + 逐 parcel 等写应答族 ack(共用循环见 blob_write)
    let parcels = blob
        .chunks_exact(LED_PARCEL_LEN)
        .enumerate()
        .map(|(index, chunk)| {
            let mut data = [0u8; LED_PARCEL_LEN];
            data.copy_from_slice(chunk);
            encode_led_parcel(index as u8, &data)
        });
    let (acks, total) = write_blob_parcels(
        transport,
        "LED 写",
        encode_led_write_start(request.slot, LED_PARCEL_COUNT as u8),
        parcels,
    )?;

    Ok(format!(
        "灯效已写入槽 {}:{},速度 {},亮度 {}\n分块写完成:{acks}/{total} 块 ack(头包 0xFF 已核对,序号不作要求),立即生效。\n注意:断电重启后本次设置会丢失;断电保持需要随后\"保存到 flash\"(05 50 03,由 config save 子命令提供)。",
        request.slot,
        effect_summary(&request.effect),
        request.effect.speed,
        request.effect.brightness,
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
