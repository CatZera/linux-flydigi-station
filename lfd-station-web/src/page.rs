//! 内嵌单页(M4-3 工单 02):`include_str!` 进二进制,离线可用。
//!
//! 无任何外链资源(不引 CDN/字体/图标);原生 JS 轮询 /api/status
//! 自动刷新;状态卡 + 灯效控制 + 震动测试。

/// 入口页本体(单文件 HTML+CSS+JS)。
pub const INDEX_HTML: &str = include_str!("page.html");
