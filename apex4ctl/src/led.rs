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
    DEFAULT_BRIGHTNESS, DEFAULT_SPEED, LED_PARCEL_COUNT, LED_PARCEL_LEN, LedEffect, LedMode, Rgb,
    encode_led_parcel, encode_led_write_start, parse_led_write_ack,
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

// ---------------------------------------------------------------------------
// CLI 参数解析与帮助。
// ---------------------------------------------------------------------------

/// 解析 `apex4ctl led` 的参数(不含子命令名本身),返回写请求。
///
/// 形态:`led <预设> [颜色…] [--speed 0-100] [--brightness 0-100] [--slot 0-3]`。
/// 颜色接受 `#RRGGBB` 或 `RRGGBB`(大小写不限),换算到 0–100% 通道。
/// 预设的颜色数规则在这里就按 [`LedMode::color_count_range`] 校验,
/// 让用户在发帧之前看到人话错误。
pub fn parse_led_args(args: &[String]) -> Result<LedRequest, String> {
    let mut positional: Vec<&str> = Vec::new();
    let mut speed = DEFAULT_SPEED;
    let mut brightness = DEFAULT_BRIGHTNESS;
    let mut slot: u8 = 0;

    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let name = arg.as_str();
        if matches!(name, "--speed" | "--brightness" | "--slot") {
            // 选项值取下一个参数;缺值直接报人话错误
            let value = iter
                .next()
                .map(String::as_str)
                .ok_or_else(|| format!("选项 {name} 缺少参数值"))?;
            match name {
                "--speed" => speed = parse_in_range(value, 0, 100, "speed")? as u8,
                "--brightness" => brightness = parse_in_range(value, 0, 100, "brightness")? as u8,
                _ => slot = parse_in_range(value, 0, LED_SLOT_MAX as i64, "配置槽")? as u8,
            }
            continue;
        }
        if name.starts_with("--") {
            return Err(format!("未知选项:{name}(见 apex4ctl led --help)"));
        }
        positional.push(name);
    }

    let preset = positional
        .first()
        .copied()
        .ok_or("缺少预设(on/breath/gradient/rainbow/off/default)")?;

    let (mode, colours): (LedMode, Vec<&str>) = match preset {
        // off/default:颜色数上限 0,跟在后面的位置参数会由颜色数校验拒绝
        "off" => (LedMode::Close, positional[1..].to_vec()),
        "default" => (LedMode::Default, positional[1..].to_vec()),
        "rainbow" => {
            // 渐变 5 色的糖:红黄绿青蓝。布局规则与 gradient 完全一致,
            // 颜色是 UI 层选择,不涉及协议发明。
            if positional.len() > 1 {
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
            (mode, positional[1..].to_vec())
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
        .map(|text| parse_colour(text))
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
fn parse_colour(text: &str) -> Result<Rgb, String> {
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

/// 解析一个 0..=max 的整数选项值。
fn parse_in_range(text: &str, min: i64, max: i64, field: &str) -> Result<i64, String> {
    let value: i64 = text
        .parse()
        .map_err(|_| format!("{field} 需要整数,实际 {text:?}"))?;
    if value < min || value > max {
        return Err(format!("{field} 必须在 {min}–{max},实际 {value}"));
    }
    Ok(value)
}

/// `apex4ctl led` 的帮助文案。
///
/// 断电语义必须写清:写入立即生效(DInput 通道),但断电重启后丢失;
/// 断电保持需要"保存到 flash"(`05 50 03`),该命令由 config save
/// 子命令提供(工单 12)。Flow/Feedback 不提供——见 docs/verified.md
/// 的待定清单。
pub fn led_usage() -> String {
    "用法:apex4ctl led <预设> [颜色…] [--speed 0-100] [--brightness 0-100] [--slot 0-3]

预设:
  on <#RRGGBB>                 常色恒亮(1 个颜色)
  breath <#RRGGBB> [颜色…]      呼吸(1–5 色,交替明暗)
  gradient <#RRGGBB> <颜色…>    渐变(2–5 色;多色即彩虹效果)
  rainbow                      渐变 5 色糖(红黄绿青蓝)
  off                          关灯
  default                      出厂灯效(蓝红绿循环)

选项:
  --speed <0-100>              循环速度(默认 50)
  --brightness <0-100>         亮度(默认 50)
  --slot <0-3>                 配置槽,LED 配置随槽存储(默认 0)

颜色形态 #RRGGBB(如 #ff0033),写入后立即生效。
断电语义:本次写入断电重启后会丢失;需要断电保持请随后执行
\"保存到 flash\"(05 50 03,由 config save 子命令提供,开发中)。"
        .to_string()
}
