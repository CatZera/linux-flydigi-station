//! `lfd-stationctl` 库:配置管理 CLI 的可测核心。
//!
//! 子命令逻辑对着 [`transport::CommandTransport`] 编写与测试:测试注入
//! [`transport::FakeTransport`] 的记录样本应答,真实传输由
//! [`transport`] 的 hidraw 实现承担(spec Testing Decisions #3)。

pub mod config;
pub mod fdgprofile;
pub mod forceadapt;
pub mod info;
pub mod install;
pub mod keymap;
pub mod led;
pub mod macros;
pub mod mode;
pub mod profile;
pub mod sleep;
pub mod status;

// 传输层/分块写/震动执行自 M4-3 起归 lfd-stationd(CLI 与守护进程共用:
// 守护进程 socket 命令走同一 CommandTransport 协议)。这里按原路径
// 再导出,既有调用方与测试不迁移。
pub use lfd_stationd::blob_write;
pub use lfd_stationd::rumble;
pub use lfd_stationd::transport;
