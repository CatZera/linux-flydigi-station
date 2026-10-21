//! hidraw 接缝:对 hidraw 节点集合与设备句柄的抽象。
//!
//! 这是 spec Testing Decisions #2(中继管线接缝)的 hidraw 半边:
//! 测试注入假节点集合与假句柄,守护进程逻辑只面向本 trait;
//! 真实实现见 [`sysfs::SysfsHidrawSource`](crate::sysfs)。

use std::io::{self, Read, Write};
use std::path::PathBuf;

/// 一个 hidraw 节点的静态信息。
///
/// 刻意不携带 VID:PID——DInput 模式四个接口共用 `04b4:2412`,
/// 它不构成任何区分;产品字符串有线/底座不同,同样不可靠。
/// 匹配依据只有 [`report_descriptor`](Self::report_descriptor)。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HidrawNode {
    /// 节点名,如 `hidraw5`(sysfs 目录名与 /dev 设备名相同)。
    pub name: String,
    /// 字符设备路径,如 `/dev/hidraw5`。
    pub dev_path: PathBuf,
    /// 完整报表描述符(sysfs `device/report_descriptor` 原始字节)。
    pub report_descriptor: Vec<u8>,
}

/// 打开后的 hidraw 设备句柄:输入流读取与命令写入共用一个节点。
///
/// `Send` 是命令通道的要求:lfd-stationctl 的真实传输在读线程里独立扫
/// 输入流(真实 File 与测试假件都满足)。
pub trait HidDevice: Read + Write + Send {}

impl<T: Read + Write + Send> HidDevice for T {}

/// hidraw 节点集合的来源(系统边界,测试注入假实现)。
pub trait HidrawSource {
    /// 当前系统全部 hidraw 节点;读不出报表描述符的节点安静略过。
    fn nodes(&self) -> Vec<HidrawNode>;

    /// 以读写方式打开节点。无权限(udev 未授权)等失败由调用方安静跳过。
    fn open(&self, node: &HidrawNode) -> io::Result<Box<dyn HidDevice>>;

    /// 以读写 + 非阻塞打开节点(中继会话用:主循环轮询驱动,阻塞读会
    /// 饿死 uhid 侧的 feature 应答)。默认退化为 [`Self::open`]——
    /// 测试假件的读行为由脚本提供,本身不会阻塞。
    fn open_nonblocking(&self, node: &HidrawNode) -> io::Result<Box<dyn HidDevice>> {
        self.open(node)
    }
}
