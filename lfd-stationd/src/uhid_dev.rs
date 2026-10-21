//! [`UhidBackend`](crate::uhid::UhidBackend) 的真实实现:开 `/dev/uhid`、
//! 写 `UHID_CREATE2` 建虚拟设备,之后非阻塞收事件、应答、送输入。
//!
//! `/dev/uhid` 是纯 read/write 协议(无 ioctl):每次 read/write 恰好
//! 一个 4376 字节事件。打开即 `O_NONBLOCK`——主循环靠轮询驱动,
//! 阻塞读会在无事件时卡死 feature 应答。
//!
//! 打不开时给出**明确错误**而非 panic:设备节点不存在 → uhid 模块
//! 未加载;权限不足 → 需要 udev 规则(随工单 08 安装)。

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use crate::uhid::{
    UHID_EVENT_SIZE, UhidBackend, UhidDevice, UhidEvent, VirtualDeviceParams, create2_event,
    destroy_event, get_report_reply_event, input2_event, parse_event, set_report_reply_event,
};

pub struct DevUhidBackend {
    path: PathBuf,
}

impl DevUhidBackend {
    /// 生产构造:真实 `/dev/uhid`。
    pub fn new() -> Self {
        Self::with_path("/dev/uhid")
    }

    /// 注入设备路径(测试失败路径用)。
    pub fn with_path(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }
}

impl Default for DevUhidBackend {
    fn default() -> Self {
        Self::new()
    }
}

fn open_uhid(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(path)
        .map_err(|err| match err.kind() {
            io::ErrorKind::NotFound => io::Error::new(
                io::ErrorKind::NotFound,
                format!(
                    "{} 不存在:内核 uhid 模块未加载(试试 modprobe uhid)",
                    path.display()
                ),
            ),
            io::ErrorKind::PermissionDenied => io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!(
                    "无权读写 {}:需要 udev 规则授权(随 lfd-stationd 安装,编号须 < 73)",
                    path.display()
                ),
            ),
            _ => err,
        })
}

impl UhidBackend for DevUhidBackend {
    fn create(&self, params: &VirtualDeviceParams) -> io::Result<Box<dyn UhidDevice>> {
        let mut file = open_uhid(&self.path)?;
        let event = create2_event(
            &params.name,
            params.vendor,
            params.product,
            &params.report_descriptor,
        );
        file.write_all(&event)?;
        Ok(Box::new(DevUhidDevice { file }))
    }
}

struct DevUhidDevice {
    file: File,
}

impl DevUhidDevice {
    /// 写一个完整事件;短写按参考实现视为错误(uhid write 要么整事件、要么失败)。
    fn write_event(&mut self, event: &[u8]) -> io::Result<()> {
        let written = self.file.write(event)?;
        if written != event.len() {
            return Err(io::Error::new(
                io::ErrorKind::WriteZero,
                format!("/dev/uhid 短写({written}/{})", event.len()),
            ));
        }
        Ok(())
    }
}

impl UhidDevice for DevUhidDevice {
    fn send_input(&mut self, report: &[u8]) -> io::Result<()> {
        self.write_event(&input2_event(report))
    }

    fn read_event(&mut self) -> io::Result<Option<UhidEvent>> {
        let mut buf = [0u8; UHID_EVENT_SIZE];
        match self.file.read(&mut buf) {
            // 非阻塞下无事件是常态;内核每次 read 至多返回一个完整事件
            Ok(0) => Ok(None),
            Ok(n) => Ok(parse_event(&buf[..n])),
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => Ok(None),
            Err(err) => Err(err),
        }
    }

    fn get_report_reply(&mut self, id: u32, err: u16, data: &[u8]) -> io::Result<()> {
        self.write_event(&get_report_reply_event(id, err, data))
    }

    fn set_report_reply(&mut self, id: u32, err: u16) -> io::Result<()> {
        self.write_event(&set_report_reply_event(id, err))
    }

    fn destroy(&mut self) -> io::Result<()> {
        // 设备已被内核移除时销毁写入会失败——尽力即可
        let _ = self.write_event(&destroy_event());
        Ok(())
    }
}
