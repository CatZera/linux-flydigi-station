//! `lfd-stationd` 守护进程库:hidraw 设备发现、监听循环、设备属主仲裁、
//! 中继管线(vendor 输入流 → /dev/uhid 虚拟 DualSense Edge)。

pub mod arbitration;
pub mod blob_write;
pub mod cli;
pub mod discovery;
pub mod hid;
pub mod hide;
pub mod install;
pub mod ipc;
pub mod json;
pub mod lcd_upload;
pub mod led;
pub mod lifecycle;
pub mod mode;
pub mod monitor;
pub mod rate;
pub mod relay;
pub mod rumble;
pub mod shared_device;
pub mod sleep;
pub mod status;
pub mod sysfs;
pub mod transport;
pub mod uhid;
pub mod uhid_dev;
pub mod usbfs;
