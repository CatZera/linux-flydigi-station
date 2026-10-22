//! `lfd-station-web` 库:本地 Web 面板(M4-3 工单 02)。
//!
//! axum 只绑 loopback(默认 127.0.0.1:19830),内嵌单页
//! (无任何外链资源)轮询 /api 状态;/api/* 把请求透传给 daemon 的
//! Unix socket(lfd-stationd::ipc,一行 JSON 一问一答)。socket 客户端
//! 走 trait 注入——测试用假件,不依赖真守护进程。

pub mod bind;
pub mod page;
pub mod server;
