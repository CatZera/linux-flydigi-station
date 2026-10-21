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

use crate::config::{parse_slot_value, read_config_blob};
use crate::transport::CommandTransport;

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
