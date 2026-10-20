//! 安装形态(工单 08):一次安装、永久生效的部署半边。
//!
//! 内容三件套:udev 规则(编号 < 73,uaccess tag 由 systemd
//! 73-seat-late.rules 消费;覆盖物理 hidraw、/dev/uhid 与虚拟 DualSense
//! 子设备)、systemd 用户服务(插上自动工作)、environment.d 的 SDL
//! 隐身配置(内容单一来源在 [`crate::hide`])。规则结构移植自
//! flydigi-apex4-linux(其规则文件 CC0-1.0、install.sh MIT)。
//!
//! 用户侧文件(服务单元、environment.d)由 [`install_user_files`] 落位;
//! udev 规则与 uhid 模块加载需要 root,安装器只暂存规则副本并给出
//! fish 语法的指引(`apex4ctl install`)。

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// udev 规则文件名。编号必须 < 73:uaccess tag 由 systemd 自己的
/// 73-seat-late.rules 消费,编号 99- 的文件等于静默无效。
pub const UDEV_RULES_NAME: &str = "72-apex4d.rules";

/// udev 规则全文(与 `assets/72-apex4d.rules` 同一文件,include 进
/// 二进制,`apex4ctl install` 暂存出来供 sudo cp)。
pub fn udev_rules() -> &'static str {
    include_str!("../assets/72-apex4d.rules")
}
