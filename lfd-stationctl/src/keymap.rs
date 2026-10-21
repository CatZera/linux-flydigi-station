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

use crate::config::read_config_blob;
use crate::transport::CommandTransport;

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
