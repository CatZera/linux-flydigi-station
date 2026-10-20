//! `apex4ctl` 库:配置管理 CLI 的可测核心。
//!
//! 子命令逻辑对着 [`transport::CommandTransport`] 假传输层编写与测试,
//! 真实传输(直连 hidraw 或经守护进程仲裁)由后续工单接入
//! (spec Testing Decisions #3)。

pub mod transport;
