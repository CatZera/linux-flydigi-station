//! `config title/use/list` 子命令(M4-5 工单 02):配置档槽位标题的
//! 查看/改名、激活槽切换与 8 槽列表。
//!
//! 语义全部来自 [`lfd_station_protocol::profile`](协议层工单 01):
//! 标题 = config blob 770..789 的 UTF-16LE(≤10 码元);切换 =
//! `05 50 05 <slot>`;当前槽查询 = `05 EB A0`(游标语义:**仅在一连串
//! 槽读之前可信**——读过任何槽之后它报告的是最后读的槽)。
//!
//! `title set` 复用既有 config/LED 写路径(diff + `--yes` 门禁、断电
//! 文案,与 `config restore`/`keymap set` 同一套写纪律);`config list`
//! 只读 config 不读 LED(T11 读序纪律:"LED 读后紧接同 id 的 config
//! 读返回上一次 config"的陷阱不出现),且**先**查询激活槽再逐槽读。

use std::io;

use lfd_station_protocol::profile::ProfileBlob;

use crate::config::read_config_blob;
use crate::transport::CommandTransport;

/// `config title get`:读指定槽的 config blob,渲染标题(770..789 的
/// UTF-16LE;空标题与畸形 UTF-16 如实区分)。
pub fn run_title_get(transport: &mut dyn CommandTransport, slot: u8) -> io::Result<String> {
    let blob = read_config_blob(transport, slot)?;
    let profile =
        ProfileBlob::parse(&blob).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let shown = match profile.read_title() {
        Some(title) if title.is_empty() => "(空,该槽未命名)".to_string(),
        Some(title) => format!("{title:?}"),
        None => "(无法解码——标题区含畸形 UTF-16)".to_string(),
    };
    Ok(format!("槽 {slot} 的标题:{shown}"))
}
