//! `lfd-stationctl` 库:配置管理 CLI 的可测核心。
//!
//! 子命令逻辑对着 [`transport::CommandTransport`] 编写与测试:测试注入
//! [`transport::FakeTransport`] 的记录样本应答,真实传输由
//! [`transport`] 的 hidraw 实现承担(spec Testing Decisions #3)。

pub mod blob_write;
pub mod config;
pub mod fdgprofile;
pub mod forceadapt;
pub mod info;
pub mod install;
pub mod keymap;
pub mod led;
pub mod macros;
pub mod rumble;
pub mod sleep;
pub mod transport;
