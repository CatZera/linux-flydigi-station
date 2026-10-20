//! `HidrawSource` 的真实实现:扫 sysfs、读报表描述符、开 /dev/hidrawN。
//!
//! 报表描述符取自 `<sysfs>/class/hidraw/hidrawN/device/report_descriptor`
//! (内核 HID 导出的二进制属性,world-readable),因此枚举与匹配不需要
//! 对设备节点的任何权限;`/dev/hidrawN` 仅在打开时才触碰,udev 未授权
//! (工单 08 之前)时打开失败、上层安静跳过。

use std::fs::{self, OpenOptions};
use std::io;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;

use crate::hid::{HidDevice, HidrawNode, HidrawSource};

pub struct SysfsHidrawSource {
    sysfs_root: PathBuf,
    dev_root: PathBuf,
}

impl SysfsHidrawSource {
    /// 生产构造:真实 sysfs 与 /dev。
    pub fn new() -> Self {
        Self::with_roots("/sys", "/dev")
    }

    /// 注入根路径(测试伪造 sysfs 树用)。
    pub fn with_roots(sysfs_root: impl Into<PathBuf>, dev_root: impl Into<PathBuf>) -> Self {
        Self {
            sysfs_root: sysfs_root.into(),
            dev_root: dev_root.into(),
        }
    }
}

impl Default for SysfsHidrawSource {
    fn default() -> Self {
        Self::new()
    }
}

impl HidrawSource for SysfsHidrawSource {
    fn nodes(&self) -> Vec<HidrawNode> {
        let entries = match fs::read_dir(self.sysfs_root.join("class/hidraw")) {
            Ok(entries) => entries,
            // 整个 class 目录不存在(极端环境):视作没有设备,安静返回
            Err(_) => return Vec::new(),
        };

        entries
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name().into_string().ok()?;
                if !name.starts_with("hidraw") {
                    return None;
                }
                // 读不出描述符的节点(未就绪/权限异常)安静略过
                let report_descriptor =
                    fs::read(entry.path().join("device/report_descriptor")).ok()?;
                let dev_path = self.dev_root.join(&name);
                Some(HidrawNode {
                    name,
                    dev_path,
                    report_descriptor,
                })
            })
            .collect()
    }

    fn open(&self, node: &HidrawNode) -> io::Result<Box<dyn HidDevice>> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&node.dev_path)?;
        Ok(Box::new(file))
    }

    /// 以读写 + 非阻塞打开节点(中继会话用:主循环轮询驱动,
    /// 阻塞读会饿死 uhid 侧的 feature 应答)。打开失败由调用方处理。
    fn open_nonblocking(&self, node: &HidrawNode) -> io::Result<Box<dyn HidDevice>> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(&node.dev_path)?;
        Ok(Box::new(file))
    }
}
