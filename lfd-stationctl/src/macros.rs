//! `macro` 子命令(M4-1 工单 03):宏区(offset 230..768)的查看与
//! JSON 文件写入。
//!
//! `show` 读当前槽 config blob,按 count 顺序渲染每个宏的绑定键/使能
//! 模式与动作时间线(t_ms → 键 → 按下/松开);`write` 严格解析 JSON 宏
//! 文件(形态见 [`lfd_station_protocol::macros`] 模块文档)后在宏区
//! upsert(同绑定键覆盖、异键追加),复用既有 config/LED 写路径
//! (diff + `--yes` 门禁、断电文案)。
//!
//! 两层独立(工单 02 既定语义):宏区与键表是两层,`macro write` **不**
//! 自动改键表——绑定键的 target(0x20 = 宏)由用户显式 `keymap set
//! <键> macro` 设置;write 的输出会按当前键表状态提醒。

use std::io;
use std::path::PathBuf;

use lfd_station_protocol::macros::{
    MACRO_REGION_END, MACRO_REGION_OFFSET, MAX_ACTIONS, MAX_MACROS, Macro, MacroEnable, MacroEvent,
    MacroTable,
};

use crate::config::{
    RestoreDiff, parse_slot_value, read_config_blob, read_led_blob, write_config_blob,
    write_led_blob,
};
use crate::keymap::describe_target;
use crate::transport::CommandTransport;
use lfd_station_protocol::keymap::{KeyId, KeyTable, KeyTarget};

/// `macro write` 的参数(文件装载前)。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MacroWriteArgs {
    /// JSON 宏文件路径(形态见 `macro --help` 与协议层模块文档)。
    pub path: PathBuf,
    /// `--slot` 覆盖(缺省 0,与 dump/keymap 的口径一致)。
    pub slot: Option<u8>,
    /// `--yes`:确认写入(config 写 = 需确认这道门)。
    pub yes: bool,
}

/// 解析 `macro write …` 形态(含开头的 `write` 单词)。
pub fn parse_macro_write_args(args: &[String]) -> Result<MacroWriteArgs, String> {
    let mut it = args.iter();
    if it.next().map(String::as_str) != Some("write") {
        return Err(format!(
            "macro 参数形态:lfd-stationctl macro write <JSON 文件> [选项…] 或 macro show [槽](实际 {:?})",
            args.first()
        ));
    }
    let path = it
        .next()
        .ok_or("缺少 JSON 宏文件路径(文件形态见 macro --help)")?
        .clone();
    let mut slot: Option<u8> = None;
    let mut yes = false;
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--yes" => yes = true,
            "--slot" => {
                let v = it.next().ok_or("--slot 需要值")?;
                slot = Some(parse_slot_value(v)?);
            }
            other => {
                return Err(format!("无法识别的参数 {other:?}(可用:--slot N --yes)"));
            }
        }
    }
    Ok(MacroWriteArgs {
        path: PathBuf::from(path),
        slot,
        yes,
    })
}

/// 装配完成的 `macro write` 请求:文件已严格解析成 [`Macro`]。
///
/// 读盘与 JSON 解析都在打开设备**之前**完成——坏文件(不存在/坏
/// JSON/未知键名/时间点越界)在人话报错后即止,一个帧都不发。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MacroWriteRequest {
    pub macro_: Macro,
    pub slot: u8,
    pub yes: bool,
}

/// 读盘 + 严格解析 JSON 宏文件,装配成完整的 write 请求。
pub fn load_macro_file(args: &MacroWriteArgs) -> Result<MacroWriteRequest, String> {
    let text = std::fs::read_to_string(&args.path)
        .map_err(|e| format!("无法读取宏文件 {}:{e}", args.path.display()))?;
    let macro_ = Macro::from_json_str(&text)
        .map_err(|e| format!("{} 不是可导入的宏文件:{e}", args.path.display()))?;
    Ok(MacroWriteRequest {
        macro_,
        slot: args.slot.unwrap_or(0),
        yes: args.yes,
    })
}

/// enable 字节的人话(SS4 `MacroEnableType`)。
fn enable_desc(enable: MacroEnable) -> &'static str {
    match enable {
        MacroEnable::None => "存储不触发",
        MacroEnable::Once => "单次",
        MacroEnable::Press => "按住执行",
        MacroEnable::Click => "点击切换",
    }
}

/// 一步动作 event 的人话。
fn event_desc(event: MacroEvent) -> &'static str {
    match event {
        MacroEvent::Press => "按下",
        MacroEvent::Release => "松开",
    }
}

/// 渲染一个宏(编号从 1):绑定键/使能 + 动作时间线。
pub(crate) fn render_macro(no: usize, macro_: &Macro) -> String {
    let mut out = format!(
        "宏 {no}:绑定键 {}(id {})| 使能:{}({})\n",
        macro_.key.name(),
        macro_.key.index(),
        macro_.enable.name(),
        enable_desc(macro_.enable),
    );
    for action in &macro_.actions {
        out.push_str(&format!(
            "  {:>6}ms  {} {}\n",
            action.t_ms,
            action.key.name(),
            event_desc(action.event),
        ));
    }
    out
}

/// `macro show`:读当前槽 config blob,渲染宏时间线。
pub fn run_macro_show(transport: &mut dyn CommandTransport, slot: u8) -> io::Result<String> {
    let blob = read_config_blob(transport, slot)?;
    let table =
        MacroTable::parse(&blob).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let macros = table.macros();
    let mut out = format!(
        "槽 {slot} 的宏区(blob 偏移 {MACRO_REGION_OFFSET}..{MACRO_REGION_END},\
         上限 {MAX_MACROS} 宏 × {MAX_ACTIONS} 步):"
    );
    if macros.is_empty() {
        out.push_str("空(0 个宏)。\n");
        return Ok(out);
    }
    out.push_str(&format!("{} 个宏\n", macros.len()));
    for (index, macro_) in macros.iter().enumerate() {
        out.push_str(&render_macro(index + 1, macro_));
    }
    Ok(out)
}

/// 两层独立的键表提醒:宏区与键表分开,`macro write` 不改键表——绑定键
/// 的 target(0x20 = 宏)由用户显式 `keymap set`;按当前键表状态给出
/// "仍需设置"或"已是宏"的人话。
fn keymap_reminder(config: &[u8], key: KeyId, slot: u8) -> io::Result<String> {
    let keymap =
        KeyTable::parse(config).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let target = keymap.row(key).target;
    Ok(match target {
        KeyTarget::Macro => format!(
            "键表提醒:键 {}(id {})的 target 已是宏(0x20),无需再改键表。\n",
            key.name(),
            key.index(),
        ),
        _ => format!(
            "键表提醒:宏区与键表是两层,macro write 不自动改键表——键 {}(id {})的\
             target 仍是{},要触发该宏需执行:lfd-stationctl keymap set {} macro --slot {slot}\n",
            key.name(),
            key.index(),
            describe_target(key, target),
            key.name(),
        ),
    })
}

/// `macro write`:JSON 宏(装载期已严格解析)upsert 进宏区,复用
/// restore 的 diff/门禁/写路径纪律(读 config → 编辑 → 读 LED → diff →
/// `--yes` → 写 config + LED → 断电文案)。
///
/// 上限拒绝发生在改任何字节**之前**([`MacroTable::set_macro`] 前置
/// 校验):满表(5 宏)追加、超 64 步、时间点越界都在读 LED/写帧前报错。
pub fn run_macro_write(
    transport: &mut dyn CommandTransport,
    req: &MacroWriteRequest,
) -> io::Result<String> {
    let current_config = read_config_blob(transport, req.slot)?;
    let mut table = MacroTable::parse(&current_config)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    table
        .set_macro(req.macro_.clone())
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
    // LED 在编辑成功后才读:拒绝路径连这趟读也省掉
    let current_led = read_led_blob(transport, req.slot)?;
    let target_blob = table.to_blob();

    let diff = RestoreDiff::compare(&current_config, &target_blob, &current_led, &current_led);
    let mut out = format!("目标:槽 {} 写入宏(按绑定键 upsert)\n", req.slot);
    out.push_str(&render_macro(1, &req.macro_));
    out.push_str("当前 vs 目标差异:\n");
    out.push_str(diff.rendered());
    out.push_str(&keymap_reminder(&current_config, req.macro_.key, req.slot)?);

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

/// `macro` 帮助文本(危险分级:config 写 = 需确认)。
pub fn macro_usage() -> String {
    "\
macro — 宏(宏区 230..767,上限 5 宏 × 每宏 64 步)
  lfd-stationctl macro show [槽] [--slot N]
  lfd-stationctl macro write <JSON 文件> [--slot N] [--yes]

JSON 宏文件形态(v3.0:t_ms 是 10ms 整倍数的累计毫秒时间点、不降):
  {
    \"version\": 1,
    \"key\": \"M1\",
    \"enable\": \"press\",
    \"actions\": [
      {\"t_ms\": 0,   \"key\": \"A\", \"event\": \"press\"},
      {\"t_ms\": 100, \"key\": \"A\", \"event\": \"release\"}
    ]
  }
  key:绑定键的人话名(如 M1..M6/C/Z/A..;键名全表见 keymap show)
  enable:none(存储不触发)/once(单次)/press(按住执行)/click(点击切换)
  actions:至少 1 步、至多 64 步;event = press(按下)/release(松开)
write 按绑定键 upsert(同键覆盖、异键追加);坏 JSON/未知键名/越界
在打开设备前就报错,不发任何帧。

两层提醒:宏区与键表独立,write 不自动改键表——绑定键的 target 仍需
keymap set <键> macro 才会触发(输出会按当前键表状态提醒)。

危险分级:config 写 = 需确认(无 --yes 只看 diff);断电丢失语义同
config restore,保存到 flash 用 config save --yes(二次确认)。"
        .to_string()
}
