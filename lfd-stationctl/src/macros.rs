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

use lfd_station_protocol::macros::{
    MACRO_REGION_END, MACRO_REGION_OFFSET, MAX_ACTIONS, MAX_MACROS, Macro, MacroEnable, MacroEvent,
    MacroTable,
};

use crate::config::read_config_blob;
use crate::transport::CommandTransport;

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
