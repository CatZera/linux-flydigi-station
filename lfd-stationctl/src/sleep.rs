//! `lfd-stationctl sleep` 子命令:执行核自 M4-4 起归
//! [`lfd_stationd::sleep`](CLI 与守护进程 socket 命令共用,led/rumble
//! 同款搬迁),这里按原路径再导出,既有调用方与测试不迁移。
//!
//! 文档把这对字节同时标为"手柄睡眠/屏幕睡眠",按同一设置处理——
//! CLI 不另设 `screen sleep`(字节相同即重复),裁决见
//! docs/verified.md U6。

pub use lfd_station_device::sleep::{run_sleep_get, run_sleep_set};
