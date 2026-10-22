//! `keymap` 子命令(M4-1 工单 03):键表区(offset 13..109)的查看与
//! 设置。
//!
//! `show` 读当前槽 config blob,把 32 键逐行渲染成人话(target 语义:
//! 本体/重映射到 X/宏/键鼠,加 turbo 状态);`set` 只改指定键的 3 字节
//! 行,复用既有 config/LED 写路径(diff + `--yes` 门禁、断电文案,与
//! `config restore`/`forceadapt set` 同一套写纪律)。
//!
//! 语义全部来自 [`lfd_station_protocol::keymap`](协议层工单 01):
//! target `0xFF`/自身 id = 本体、`0x20` 宏、`0xFE` 键鼠、其他 = 重映射
//! 到该键 id;turbo `freq > 0` 且 `enable > 0` 才激活。

use std::io;

use lfd_station_protocol::keymap::{
    KEY_TABLE_END, KEY_TABLE_OFFSET, KeyId, KeyRow, KeyTable, KeyTarget, TurboEnable,
};

use crate::config::{
    RestoreDiff, parse_slot_value, read_config_blob, read_led_blob, write_config_blob,
    write_led_blob,
};
use crate::transport::CommandTransport;

/// 连发设置(`--turbo`,可与任意 target 组合;只改连发时目标写 identity)。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurboSpec {
    /// 开连发:press(按住)/click(点击),频率 1–255(0 = 不激活,拒绝)。
    On { enable: TurboEnable, freq: u8 },
    /// 关连发:enable 字节写 0,频率字节保留设备当前值(参考实现纪律)。
    Off,
}

/// 一次 `keymap set` 请求(CLI 层已解析、键名/目标/连发均已校验)。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeymapSetRequest {
    pub slot: u8,
    pub key: KeyId,
    pub target: KeyTarget,
    pub turbo: Option<TurboSpec>,
    pub yes: bool,
}

/// 解析一个键参数:键名([`KeyId::name`],如 A/M1/C/上)或 0–31 的键 id。
fn parse_key_word(word: &str) -> Result<KeyId, String> {
    if let Some(key) = KeyId::from_name(word) {
        return Ok(key);
    }
    let id: i64 = word.parse().map_err(|_| {
        format!("键不认识:{word:?}(键名如 A/B/X/Y/M1/C/上,或 0–31 的键 id;全表见 keymap show)")
    })?;
    if !(0..=i64::from(KeyId::MAX_INDEX)).contains(&id) {
        return Err(format!("键 id 越界:{id}(0–31;键名全表见 keymap show)"));
    }
    KeyId::from_index(id as u8).ok_or_else(|| format!("键 id 越界:{id}"))
}

/// 解析一个目标参数:identity|键名/键 id|macro|keymouse(中文别名同认)。
fn parse_target_word(word: &str) -> Result<KeyTarget, String> {
    match word {
        "identity" | "本体" => Ok(KeyTarget::Identity),
        "macro" | "宏" => Ok(KeyTarget::Macro),
        "keymouse" | "键鼠" => Ok(KeyTarget::KeyboardMouse),
        _ => Ok(KeyTarget::Remap(parse_key_word(word)?)),
    }
}

/// 解析 `keymap set …` 形态(含开头的 `set` 单词)。
///
/// 形态:`set <键> <目标> [--turbo press|click --freq N | --turbo off]
/// [--slot 0-7] [--yes]`。键名/目标/连发范围全部在解析层校验——让用户
/// 在打开设备、发任何帧之前看到人话错误。
pub fn parse_keymap_set_args(args: &[String]) -> Result<KeymapSetRequest, String> {
    let mut it = args.iter();
    if it.next().map(String::as_str) != Some("set") {
        return Err(format!(
            "keymap 参数形态:lfd-stationctl keymap set <键> <目标> [选项…] 或 keymap show [槽](实际 {:?})",
            args.first()
        ));
    }
    let key = parse_key_word(
        it.next()
            .ok_or("缺少键:键名(如 A/M1/C/上)或 0–31 的键 id")?,
    )?;
    let target = parse_target_word(
        it.next()
            .ok_or("缺少目标:identity|键名/键 id|macro|keymouse")?,
    )?;

    let mut slot: u8 = 0;
    let mut yes = false;
    let mut turbo_enable: Option<TurboEnable> = None;
    let mut freq: Option<u8> = None;
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--yes" => yes = true,
            "--slot" => {
                let v = it.next().ok_or("--slot 需要值")?;
                slot = parse_slot_value(v)?;
            }
            "--turbo" => {
                let v = it.next().ok_or("--turbo 需要值:press|click|off")?;
                turbo_enable = Some(match v.as_str() {
                    "press" => TurboEnable::Press,
                    "click" => TurboEnable::Click,
                    "off" => TurboEnable::Close,
                    other => {
                        return Err(format!(
                            "--turbo 的值只能是 press(按住连发)/click(点击切换)/off(关闭),实际 {other:?}"
                        ));
                    }
                });
            }
            "--freq" => {
                let v = it.next().ok_or("--freq 需要一个 1–255 整数值")?;
                let n: i64 = v
                    .parse()
                    .map_err(|_| format!("--freq 的值必须是整数,实际 {v}"))?;
                if !(1..=255).contains(&n) {
                    return Err(format!(
                        "--freq 必须在 1–255(0 = 不激活,要关闭连发用 --turbo off),实际 {v}"
                    ));
                }
                freq = Some(n as u8);
            }
            other => {
                return Err(format!(
                    "无法识别的参数 {other:?}(可用:--turbo press|click|off --freq N --slot N --yes)"
                ));
            }
        }
    }
    let turbo = match (turbo_enable, freq) {
        (None, None) => None,
        (Some(TurboEnable::Close), None) => Some(TurboSpec::Off),
        (Some(TurboEnable::Close), Some(_)) => {
            return Err("关闭连发(--turbo off)不需要 --freq(设备上的频率字节原样保留)".into());
        }
        (Some(enable), Some(freq)) => Some(TurboSpec::On { enable, freq }),
        (Some(_), None) => {
            return Err("--turbo press|click 需要同时给 --freq N(1–255)".into());
        }
        (None, Some(_)) => return Err("--freq 需要与 --turbo press|click 同用".into()),
    };
    Ok(KeymapSetRequest {
        slot,
        key,
        target,
        turbo,
        yes,
    })
}

/// 一个键表行的渲染:键名(id)→ target 人话,再按需带连发状态。
fn render_row(key: KeyId, row: &KeyRow) -> String {
    let turbo = if row.is_turbo_active() {
        match row.turbo_enable {
            TurboEnable::Press => format!(" | 连发:按住(press)频率 {}", row.turbo_freq),
            TurboEnable::Click => format!(" | 连发:点击(click)频率 {}", row.turbo_freq),
            TurboEnable::Close => String::new(), // is_turbo_active 已排除
        }
    } else if row.turbo_enable != TurboEnable::Close {
        // enable 开着但频率 0:按 spec 定义不算激活,如实标注原始字节
        format!(
            " | 连发未激活:enable={} 频率 {}({} 频率为 0,不生效)",
            row.turbo_enable.as_byte(),
            row.turbo_freq,
            match row.turbo_enable {
                TurboEnable::Press => "按住",
                _ => "点击",
            }
        )
    } else {
        String::new()
    };
    format!(
        "  {}(id {}):{}{}\n",
        key.name(),
        key.index(),
        describe_target(key, row.target),
        turbo
    )
}

/// target 的人话描述(show 与 set 的目标行/键表提醒共用)。
pub(crate) fn describe_target(key: KeyId, target: KeyTarget) -> String {
    match target {
        KeyTarget::Identity => "本体".to_string(),
        // 解码不会产出 Remap(自身)(同 id 归一为 identity),只有用户
        // 显式 set 时可能遇到——如实说明两者同义。
        KeyTarget::Remap(to) if to == key => {
            format!("本体(重映射到自身 {} 与 identity 同义)", to.name())
        }
        KeyTarget::Remap(to) => format!("重映射到 {}(id {})", to.name(), to.index()),
        KeyTarget::Macro => "宏(macro)".to_string(),
        KeyTarget::KeyboardMouse => "键鼠(keymouse)".to_string(),
    }
}

/// `keymap show`:读当前槽 config blob,渲染 32 键全表。
pub fn run_keymap_show(transport: &mut dyn CommandTransport, slot: u8) -> io::Result<String> {
    let blob = read_config_blob(transport, slot)?;
    let table =
        KeyTable::parse(&blob).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let mut out = format!(
        "槽 {slot} 的键表(32 键,blob 偏移 {KEY_TABLE_OFFSET}..{KEY_TABLE_END},\
         每键 target/turboEnable/turboFreq 三字节):\n"
    );
    for index in 0..32 {
        let key = KeyId::from_index(index).expect("0..32 全部是合法键");
        out.push_str(&render_row(key, &table.row(key)));
    }
    Ok(out)
}

/// `keymap set`:只改指定键的 3 字节行,复用 restore 的 diff/门禁/写
/// 路径纪律(读 config+LED → 结构化编辑 → diff → `--yes` → 写
/// config + LED → 断电文案;与 `forceadapt set` 同一先例)。
pub fn run_keymap_set(
    transport: &mut dyn CommandTransport,
    req: &KeymapSetRequest,
) -> io::Result<String> {
    let current_config = read_config_blob(transport, req.slot)?;
    let current_led = read_led_blob(transport, req.slot)?;

    let mut table = KeyTable::parse(&current_config)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    table.set_target(req.key, req.target);
    if let Some(turbo) = req.turbo {
        let freq = match turbo {
            // 关连发:保留设备当前频率字节(参考实现 .close 分支同样保留)
            TurboSpec::Off => table.row(req.key).turbo_freq,
            TurboSpec::On { freq, .. } => freq,
        };
        table.set_turbo(req.key, turbo_enable_of(turbo), freq);
    }
    let target_blob = table.to_blob();

    let diff = RestoreDiff::compare(&current_config, &target_blob, &current_led, &current_led);
    let mut out = format!(
        "目标:槽 {} 键 {}(id {})→ {}\n",
        req.slot,
        req.key.name(),
        req.key.index(),
        describe_target(req.key, req.target),
    );
    if let Some(turbo) = req.turbo {
        out.push_str(&format!("连发:{}\n", describe_turbo(turbo)));
    }
    out.push_str("当前 vs 目标差异:\n");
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

    let (cfg_acks, cfg_total) = write_config_blob(transport, req.slot, &target_blob)?;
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

/// [`TurboSpec`] 回落到协议层的 enable 值。
fn turbo_enable_of(turbo: TurboSpec) -> TurboEnable {
    match turbo {
        TurboSpec::Off => TurboEnable::Close,
        TurboSpec::On { enable, .. } => enable,
    }
}

/// `--turbo` 请求的人话描述(目标行摘要用)。
fn describe_turbo(turbo: TurboSpec) -> String {
    match turbo {
        TurboSpec::Off => "关闭(频率字节保留设备当前值)".to_string(),
        TurboSpec::On { enable, freq } => match enable {
            TurboEnable::Press => format!("按住连发(press),频率 {freq}"),
            TurboEnable::Click => format!("点击切换连发(click),频率 {freq}"),
            TurboEnable::Close => "关闭".to_string(),
        },
    }
}

/// `keymap` 帮助文本(危险分级:config 写 = 需确认)。
pub fn keymap_usage() -> String {
    "\
keymap — 按键映射(键表区 13..108,32 键 × target/turboEnable/turboFreq)
  lfd-stationctl keymap show [槽] [--slot N]
  lfd-stationctl keymap set <键> <目标> [--turbo press|click --freq N] [--slot N] [--yes]

键 = 键名(A/B/X/Y/L1/L2/M1..M6/C/Z/Fn/上/下/左/右…全表见 keymap show)
      或 0–31 的键 id;目标同样认键名或键 id。
目标:
  identity      恢复本体(target 0xFF)
  <键名/键 id>  重映射到该键
  macro         宏(target 0x20;宏内容由 macro write 写入)
  keymouse      键鼠(target 0xFE;pad 侧固件行为,vendor 流仍上报该键)
连发(--turbo,可与任意目标组合;只改连发不改映射时目标写 identity):
  --turbo press --freq N   按住连发(频率 1–255)
  --turbo click --freq N   点击切换连发(频率 1–255)
  --turbo off              关闭连发(设备上的频率字节保留)

危险分级:config 写 = 需确认(无 --yes 只看 diff);断电丢失语义同
config restore,保存到 flash 用 config save --yes(二次确认)。"
        .to_string()
}
