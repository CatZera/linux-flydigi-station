//! `forceadapt` 子命令(M4-2 工单 02):ForceAdapt 扳机 adapter 块的
//! 查看与设置。
//!
//! `show` 读当前槽 config blob,渲染两扳机的模式/参数/bind;
//! `set` 构造目标 blob(只改指定侧 20 字节),diff + `--yes` 门禁后
//! 走既有 config/LED 写路径(与 `config restore` 同一套写纪律与断电
//! 文案;危险分级:config 写 = 需确认)。
//!
//! 诚实边界:Apex 4 的扳机物理效果未证实(`IsSupportTriggerVibration`
//! 对 k2 为 false);本命令写的是 profile adapter 块——与 pad 自身
//! "Trig mode" 屏幕菜单同路径。物理生效与否见 docs/verified.md。

use std::io;

use lfd_station_protocol::forceadapt::{
    ADAPTER_L_OFFSET, AdapterConfig, AdapterMode, Side, TriggerAdapter,
};

use crate::config::{
    RestoreDiff, read_config_blob, read_led_blob, write_config_blob, write_led_blob,
};
use crate::transport::CommandTransport;

/// 一次 set 请求(CLI 层已解析、已按 UI 范围校验由 `to_block` 兜底)。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ForceAdaptRequest {
    pub slot: u8,
    pub side: Side,
    pub config: AdapterConfig,
    pub yes: bool,
}

/// 解析 `forceadapt set …` 形态(含开头的 `set` 单词)。
///
/// 形态:`set <L|R> <模式> [模式参数…] [--slot 0-7] [--yes]`。
/// 模式参数:normal 无;racing `--start --damping`;recoil
/// `--start --force --strength --freq [--out]`;sniper `--start --stroke
/// --resistance [--out]`;lock `--pos`;vibration `--block --scale
/// --stroke --freq`。全部为 0–255 整数,语义范围由协议层校验。
pub fn parse_forceadapt_args(args: &[String]) -> Result<ForceAdaptRequest, String> {
    let mut it = args.iter();
    if it.next().map(String::as_str) != Some("set") {
        return Err(format!(
            "forceadapt 参数形态:lfd-stationctl forceadapt set <L|R> <模式> [参数…] 或 forceadapt show [槽](实际 {:?})",
            args.first()
        ));
    }
    let side = match it.next().map(String::as_str) {
        Some("L") => Side::Left,
        Some("R") => Side::Right,
        other => return Err(format!("侧必须是 L 或 R,实际 {other:?}")),
    };
    let mode = it
        .next()
        .ok_or("缺少模式:normal|racing|recoil|sniper|lock|vibration")?;

    let mut slot: u8 = 0;
    let mut yes = false;
    let mut out = false;
    let mut nums: Vec<(String, u8)> = Vec::new();
    let take_num = |name: &str, it: &mut std::slice::Iter<String>| -> Result<u8, String> {
        let v = it
            .next()
            .ok_or_else(|| format!("--{name} 需要一个 0–255 整数值"))?;
        v.parse::<u8>()
            .map_err(|_| format!("--{name} 的值必须是 0–255 整数,实际 {v}"))
    };
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--yes" => yes = true,
            "--out" => out = true,
            "--slot" => {
                let v = it.next().ok_or("--slot 需要值")?;
                slot = crate::config::parse_slot_value(v)?;
            }
            other if other.starts_with("--") => {
                let name = other.trim_start_matches('-').to_string();
                let v = take_num(&name, &mut it)?;
                nums.push((name, v));
            }
            other => {
                return Err(format!(
                    "无法识别的参数 {other:?}(模式参数都用 --名字 值 形态)"
                ));
            }
        }
    }
    let get = |name: &str| -> Result<u8, String> {
        nums.iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| *v)
            .ok_or_else(|| format!("模式 {mode} 需要 --{name}"))
    };
    let config = match mode.as_str() {
        "normal" => AdapterConfig::Normal,
        "racing" => AdapterConfig::Racing {
            start: get("start")?,
            damping: get("damping")?,
        },
        "recoil" => AdapterConfig::Recoil {
            start: get("start")?,
            start_force: get("force")?,
            strength: get("strength")?,
            freq: get("freq")?,
            out,
        },
        "sniper" => AdapterConfig::Sniper {
            start: get("start")?,
            stroke: get("stroke")?,
            resistance: get("resistance")?,
            out,
        },
        "lock" => AdapterConfig::Lock { pos: get("pos")? },
        "vibration" => AdapterConfig::Vibration {
            block: get("block")?,
            scale: get("scale")?,
            stroke: get("stroke")?,
            freq: get("freq")?,
        },
        other => {
            return Err(format!(
                "未知模式 {other:?}:normal|racing|recoil|sniper|lock|vibration"
            ));
        }
    };
    // 范围校验在解析层就做(UI 范围,见 AdapterConfig::validate)——
    // 让用户在打开设备、发任何帧之前看到人话错误
    config.validate()?;
    Ok(ForceAdaptRequest {
        slot,
        side,
        config,
        yes,
    })
}

/// 解析 `forceadapt show [槽]`(可加 `--slot N`,与位置参数二选一)。
pub fn parse_show_args(args: &[String]) -> Result<u8, String> {
    let mut slot: Option<u8> = None;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--slot" => {
                let v = it.next().ok_or("--slot 需要值")?;
                slot = Some(crate::config::parse_slot_value(v)?);
            }
            other if !other.starts_with('-') && slot.is_none() => {
                slot = Some(crate::config::parse_slot_value(other)?);
            }
            other => return Err(format!("无法识别的参数 {other:?}")),
        }
    }
    Ok(slot.unwrap_or(0))
}

/// 渲染一个扳机块(模式 + 按模式命名的参数 + bind 概要)。
fn render_block(name: &str, block: &TriggerAdapter) -> String {
    let p = block.params();
    let bind = block.bind();
    let line = match block.mode() {
        Ok(AdapterMode::Normal) => format!("{name}:常规(参数 {p:?})"),
        Ok(AdapterMode::Racing) => {
            format!("{name}:赛车 start={} damping={} out={}", p[0], p[1], p[2])
        }
        Ok(AdapterMode::Recoil) => format!(
            "{name}:后坐力(机枪) start={} force={} strength={} freq={} out={}",
            p[0], p[1], p[2], p[3], p[4]
        ),
        Ok(AdapterMode::Sniper) => format!(
            "{name}:狙击 start={} stroke={} resistance={} out={}",
            p[0], p[1], p[2], p[4]
        ),
        Ok(AdapterMode::Lock) => format!("{name}:扳机锁 pos={}(固定 250,1)", p[0]),
        Ok(AdapterMode::Vibration) => format!(
            "{name}:震动(握把同步) block={} scale={} stroke={} freq={}",
            bind.filter, bind.scale, p[0], p[1]
        ),
        Err(b) => format!(
            "{name}:未知模式(type {b:#04x}),原始字节 {:?}",
            block.bytes()
        ),
    };
    format!(
        "{line}\n  bind:type {} filter {} scale {} params {:?} border {}",
        bind.bind_type, bind.filter, bind.scale, bind.params, bind.border
    )
}

/// `forceadapt show`:读当前槽,渲染两扳机。
pub fn run_forceadapt_show(transport: &mut dyn CommandTransport, slot: u8) -> io::Result<String> {
    let blob = read_config_blob(transport, slot)?;
    let left = TriggerAdapter::from_blob(&blob, Side::Left)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let right = TriggerAdapter::from_blob(&blob, Side::Right)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    Ok(format!(
        "槽 {slot} 的 ForceAdapt 扳机(blob 偏移 {ADAPTER_L_OFFSET}/205,各 20 字节):\n{}\n{}",
        render_block("左扳机", &left),
        render_block("右扳机", &right),
    ))
}

/// `forceadapt set`:构造只改指定侧 20 字节的目标 blob,复用 restore
/// 的 diff/门禁/写路径纪律(读 config+LED → diff → `--yes` → 写
/// config + LED → 断电文案)。
pub fn run_forceadapt(
    transport: &mut dyn CommandTransport,
    req: &ForceAdaptRequest,
) -> io::Result<String> {
    let block = req
        .config
        .to_block()
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;

    let current_config = read_config_blob(transport, req.slot)?;
    let current_led = read_led_blob(transport, req.slot)?;

    let mut target = current_config.clone();
    block.write_into(&mut target, req.side);

    let diff = RestoreDiff::compare(&current_config, &target, &current_led, &current_led);
    let mut out = format!(
        "目标:槽 {} {} 扳机 → {}\n当前 vs 目标差异:\n",
        req.slot,
        match req.side {
            Side::Left => "左",
            Side::Right => "右",
        },
        req.config.describe(),
    );
    out.push_str(diff.rendered());

    if !req.yes {
        out.push_str(
            "未写入:以上差异仅展示。确认后加 --yes 才会写入\
             (危险分级:config 写 = 需确认)。\n",
        );
        return Ok(out);
    }
    if diff.is_noop() {
        out.push_str("当前配置与目标一致,无需写入。\n");
        return Ok(out);
    }

    let (cfg_acks, cfg_total) = write_config_blob(transport, req.slot, &target)?;
    // LED 未变,原样回写以保持与 restore 相同的落盘路径(config→LED)
    let (led_acks, led_total) = write_led_blob(transport, req.slot, &current_led)?;
    out.push_str(&format!(
        "已写入槽 {}:config blob {cfg_acks}/{cfg_total} 块 ack + LED blob {led_acks}/{led_total} 块 ack(原样回写)。\n\
         注意:写入尚未保存到 flash——**断电/重启后本次修改会丢失**;确认生效后\
         执行 lfd-stationctl config save --yes 保存到 flash(第二道确认)。\n",
        req.slot,
    ));
    Ok(out)
}

/// `forceadapt` 帮助文本。
pub fn forceadapt_usage() -> String {
    "\
forceadapt — ForceAdapt 扳机效果(profile adapter 块)
  lfd-stationctl forceadapt show [槽] [--slot N]
  lfd-stationctl forceadapt set <L|R> <模式> [参数…] [--slot N] [--yes]

模式与参数(0–255,范围由协议层校验):
  normal
  racing   --start(0–192) --damping(1–255)
  recoil   --start(0–192) --force --strength --freq(1–255) [--out]
  sniper   --start(0–192) --stroke --resistance(1–255) [--out]
  lock     --pos(20–200)
  vibration --block(1–255) --scale(0–200) --stroke(1–200) --freq(1–255)

危险分级:config 写 = 需确认(无 --yes 只看 diff);断电丢失语义同
config restore,保存到 flash 用 config save --yes(二次确认)。
注:Apex 4 扳机物理效果未证实(与 pad 屏幕 \"Trig mode\" 菜单同路径),见 docs/verified.md。"
        .to_string()
}
