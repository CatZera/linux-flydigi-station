//! Flydigi Apex 4 vendor 协议共享 crate。
//!
//! 守护进程 `lfd-stationd` 与 CLI `lfd-stationctl` 共同建立在它之上:
//! 报表描述符识别、输入报文 0x04 解码、命令通道 05 系编码、IMU 校准常数。
//! 协议事实的唯一来源是调研仓库的
//! `flydigi-apex4-linux/docs/PROTOCOL.md`,金样本测试逐字取自其原文。

pub mod blob;
pub mod calibration;
pub mod command;
pub mod discovery;
pub mod dualsense;
pub mod forceadapt;
pub mod gamepad_config;
pub mod ipc;
pub mod keymap;
pub mod led;
pub mod macros;
pub mod profile;
pub mod vendor_input;
pub mod xinput_screen;
