//! `apex4d` 守护进程库:hidraw 设备发现、监听循环、设备属主仲裁;
//! 中继管线(后续工单)。

pub mod arbitration;
pub mod discovery;
pub mod hid;
pub mod monitor;
pub mod relay;
pub mod sysfs;
pub mod uhid;
pub mod uhid_dev;
