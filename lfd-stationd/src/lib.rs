//! `lfd-stationd` 守护进程库:监听循环、中继管线(vendor 输入流 →
//! /dev/uhid 虚拟 DualSense Edge)、LCD 上传与 Unix socket IPC 服务。

pub mod cli;
pub mod ipc;
pub mod lcd_upload;
pub mod lifecycle;
pub mod rate;
pub mod relay;
pub mod status;
pub mod uhid;
pub mod uhid_dev;

// 共享设备层已提取至 `lfd-station-device`;保留常用再导出以兼容既有测试。
pub use lfd_station_device::{
    arbitration, hid, hide, led, mode, rumble, shared_device, sleep, sysfs, transport, usbfs,
};
