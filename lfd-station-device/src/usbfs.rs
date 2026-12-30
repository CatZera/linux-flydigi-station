//! usbfs 边界:绕过内核驱动对 XInput 接口(interface 0)做原始
//! interrupt 传输,供 LCD 屏幕上传使用(M4-4 工单 03)。
//!
//! 事实来源:mac protocol.md §1(XInput 模式 = `045e:028e` 单接口,
//! vendor 通道在 interface 0:interrupt **OUT ep5**、**IN ep1**,各 64 B;
//! 内核驱动(xpad)独占它,须先 detach 再 claim)与实机验证过的
//! `switch-to-dinput.py`(usbfs ioctl 封装:detach → claim → URB 收发)。
//!
//! 分层:
//!
//! - [`UsbFs`]/[`UsbDevice`] 是系统边界接缝(测试注入假件,spec
//!   Testing Decisions);扫描半边(sysfs 找 VID:PID → /dev/bus/usb
//!   路径)与 HidrawSource 同款注入根路径,可离线测(tests/usbfs.rs);
//! - ioctl 半边([`SysfsUsbDevice`])是硬件边界,逐行移植自上述脚本,
//!   不做单测——测试全部走假件,**绝不向真设备发任何命令**。
//!
//! 用法约定(上传编排遵守):
//!
//! - XInput 接管:`open(XINPUT)` → `detach_kernel_driver`(xpad 让位,
//!   ENODATA/EINVAL = 本来没绑驱动,按成功)→ `claim_interface`;
//! - `write_urb`/`read_urb` 是"提交 URB + 等 reap"的同步封装;
//!   **重枚举竞态**:发出触发重枚举的命令(`A5 17`)后设备消失,
//!   reap 报 ENODEV/ENOENT 视为"已发出"(脚本同款语义),不算错误。

use std::fs;
use std::io;
use std::path::PathBuf;
use std::time::Duration;

/// XInput 模式 VID:PID(Xbox 360 pad 仿真;上传通道)。
pub const XINPUT_VID: u16 = 0x045E;
pub const XINPUT_PID: u16 = 0x028E;
/// DInput 模式 VID:PID(四 HID 接口;中继本体的形态)。
pub const DINPUT_VID: u16 = 0x04B4;
pub const DINPUT_PID: u16 = 0x2412;

/// XInput interface 0 的 interrupt OUT 端点(ep5,§1)。
const EP_OUT: u8 = 0x05;
/// XInput interface 0 的 interrupt IN 端点(ep1,§1;应答住的 64B 报文)。
const EP_IN: u8 = 0x81;
/// 单接口设备的接口号(xpad 独占的就是它)。
const IFACE: u32 = 0;
/// 一次 URB 收发的缓冲上限(XInput 报文 64 B)。
const URB_BUF_LEN: usize = 64;
/// reap 的 `poll(POLLOUT)` 单次等待上限(20 ms,兼顾响应与重枚举检查)。
const REAP_POLL_TIMEOUT_MS: u128 = 20;

/// 一个已打开的 usbfs 设备(XInput interface 0 的原始传输)。
pub trait UsbDevice: Send {
    /// 让内核驱动(xpad)让出接口;本来没绑驱动按成功(ENODATA/EINVAL)。
    fn detach_kernel_driver(&mut self) -> io::Result<()>;
    /// 声明接口 0 的独占使用权。
    fn claim_interface(&mut self) -> io::Result<()>;
    /// 同步写一个 interrupt OUT URB(ep5)。
    fn write_urb(&mut self, data: &[u8]) -> io::Result<()>;
    /// 同步读一个 interrupt IN URB(ep1,≤64 B);期限内无数据报
    /// [`io::ErrorKind::TimedOut`]。
    fn read_urb(&mut self, timeout: Duration) -> io::Result<Vec<u8>>;
}

/// usbfs 的总线视图:VID:PID 探测与打开。
pub trait UsbFs: Send + Sync {
    /// VID:PID 当前是否在总线(无副作用的探测,轮询等待用)。
    fn present(&self, vid: u16, pid: u16) -> bool;
    /// 打开 VID:PID 的 /dev/bus/usb 节点(O_RDWR)。
    fn open(&self, vid: u16, pid: u16) -> io::Result<Box<dyn UsbDevice>>;

    /// XInput 接管:open(045e:028e) → detach xpad → claim interface 0。
    fn claim_xinput(&self) -> io::Result<Box<dyn UsbDevice>> {
        let mut device = self.open(XINPUT_VID, XINPUT_PID).map_err(|err| {
            io::Error::new(
                err.kind(),
                format!("打开 {XINPUT_VID:04x}:{XINPUT_PID:04x} 失败({err})"),
            )
        })?;
        device.detach_kernel_driver().map_err(|err| {
            io::Error::other(format!(
                "detach 内核驱动 xpad 失败(需要 root/udev 权限):{err}"
            ))
        })?;
        device.claim_interface().map_err(|err| {
            io::Error::other(format!("声明 interface 0 失败(可能被其他程序占用):{err}"))
        })?;
        Ok(device)
    }
}

/// 真实实现:扫 sysfs 总线树,ioctl 直驱 /dev/bus/usb。
pub struct SysfsUsbFs {
    sysfs_root: PathBuf,
    dev_root: PathBuf,
}

impl SysfsUsbFs {
    /// 生产构造:真实 sysfs 与 /dev。
    pub fn new() -> Self {
        Self::with_roots("/sys", "/dev")
    }

    /// 注入根路径(测试伪造 sysfs 树用,与 SysfsHidrawSource 同款)。
    pub fn with_roots(sysfs_root: impl Into<PathBuf>, dev_root: impl Into<PathBuf>) -> Self {
        Self {
            sysfs_root: sysfs_root.into(),
            dev_root: dev_root.into(),
        }
    }

    /// 扫描半边的公共本体:命中返回 /dev/bus/usb/BBB/DDD 路径。
    fn scan(&self, vid: u16, pid: u16) -> Option<PathBuf> {
        let dir = self.sysfs_root.join("bus/usb/devices");
        let entries = fs::read_dir(dir).ok()?;
        for entry in entries.flatten() {
            let base = entry.path();
            let read = |name: &str| fs::read_to_string(base.join(name)).ok();
            let Some(found_vid) = read("idVendor") else {
                continue;
            };
            let Some(found_pid) = read("idProduct") else {
                continue;
            };
            if found_vid.trim() != format!("{vid:04x}") || found_pid.trim() != format!("{pid:04x}")
            {
                continue;
            }
            let (Some(bus), Some(dev)) = (read("busnum"), read("devnum")) else {
                continue;
            };
            let (Ok(bus), Ok(dev)) = (bus.trim().parse::<u32>(), dev.trim().parse::<u32>()) else {
                continue;
            };
            return Some(self.dev_root.join(format!("bus/usb/{bus:03}/{dev:03}")));
        }
        None
    }

    /// 路径解析本体(测试观察扫描结果用;`present`/`open` 共用)。
    pub fn device_path(&self, vid: u16, pid: u16) -> Option<PathBuf> {
        self.scan(vid, pid)
    }
}

impl Default for SysfsUsbFs {
    fn default() -> Self {
        Self::new()
    }
}

impl UsbFs for SysfsUsbFs {
    fn present(&self, vid: u16, pid: u16) -> bool {
        self.scan(vid, pid).is_some()
    }

    fn open(&self, vid: u16, pid: u16) -> io::Result<Box<dyn UsbDevice>> {
        let path = self.scan(vid, pid).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                format!("未找到 {vid:04x}:{pid:04x} 的 USB 设备(未枚举或已拔出)"),
            )
        })?;
        // SAFETY: open(2) 只返回新的 fd 或 -1;O_RDWR 供 ioctl 读写两向
        let fd = unsafe {
            libc::open(
                std::ffi::CString::new(path.as_os_str().as_encoded_bytes())?.as_ptr(),
                libc::O_RDWR,
            )
        };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Box::new(SysfsUsbDevice { fd }))
    }
}

// ---------------------------------------------------------------------------
// ioctl 半边:实机验证脚本的逐行移植(硬件边界,测试不触碰)
// ---------------------------------------------------------------------------

/// `struct usbdevfs_urb`(`repr(C)` 对齐内核原生布局)。
#[repr(C)]
struct UsbdevfsUrb {
    urb_type: u8,
    endpoint: u8,
    status: i32,
    flags: u32,
    buffer: *mut u8,
    buffer_length: i32,
    actual_length: i32,
    start_frame: i32,
    number_of_packets: i32,
    error_count: i32,
    signr: u32,
    usercontext: *mut u8,
}

/// interrupt 传输类型(USBDEVFS_URB_TYPE_INTERRUPT)。
const URB_TYPE_INTERRUPT: u8 = 1;

/// `struct usbdevfs_ioctl`(detach 内核驱动用的复用器)。
#[repr(C)]
struct UsbdevfsCtl {
    ifno: i32,
    ioctl_code: i32,
    data: *mut core::ffi::c_void,
}

/// `_IOC(dir,type,nr,size)`:与内核同式(方向 2 位 << 30、大小 14 位
/// << 16、幻数 8 位 << 8、序号 8 位)。脚本的硬编码数即它的展开值。
const fn ioc(dir: u32, nr: u8, size: usize) -> libc::c_ulong {
    let dir = (dir as libc::c_ulong) << 30;
    let size = (size as libc::c_ulong) << 16;
    let magic = (b'U' as libc::c_ulong) << 8;
    dir | size | magic | (nr as libc::c_ulong)
}

const IOC_NONE: u32 = 0;
const IOC_WRITE: u32 = 1;
const IOC_READ: u32 = 2;

/// USBDEVFS_DISCONNECT = `_IO('U', 22)`:让当前绑定的内核驱动让位。
const USBDEVFS_DISCONNECT: libc::c_ulong = ioc(IOC_NONE, 22, 0);
/// USBDEVFS_IOCTL = `_IOWR('U', 18, struct usbdevfs_ioctl)`:复用器。
const USBDEVFS_IOCTL: libc::c_ulong = ioc(IOC_READ | IOC_WRITE, 18, 16);
/// USBDEVFS_CLAIMINTERFACE = `_IOR('U', 15, unsigned int)`。
const USBDEVFS_CLAIMINTERFACE: libc::c_ulong = ioc(IOC_READ, 15, 4);
/// USBDEVFS_RELEASEINTERFACE = `_IOR('U', 16, unsigned int)`。
const USBDEVFS_RELEASEINTERFACE: libc::c_ulong = ioc(IOC_READ, 16, 4);
/// USBDEVFS_SUBMITURB = `_IOR('U', 10, struct usbdevfs_urb)`。
const USBDEVFS_SUBMITURB: libc::c_ulong = ioc(IOC_READ, 10, 56);
/// USBDEVFS_DISCARDURB = `_IO('U', 11)`:取消未完成的 URB。
const USBDEVFS_DISCARDURB: libc::c_ulong = ioc(IOC_NONE, 11, 0);
/// USBDEVFS_REAPURB = `_IOW('U', 12, void *)`:阻塞收割(discard 后回收)。
const USBDEVFS_REAPURB: libc::c_ulong = ioc(IOC_WRITE, 12, 8);
/// USBDEVFS_REAPURBNDELAY = `_IOW('U', 13, void *)`:非阻塞收割。
const USBDEVFS_REAPURBNDELAY: libc::c_ulong = ioc(IOC_WRITE, 13, 8);
/// 写 URB 默认超时。
const WRITE_URB_TIMEOUT: Duration = Duration::from_secs(2);

/// 已打开的 usbfs 设备(fd 的宿主;Drop 时尽力 release + close)。
pub struct SysfsUsbDevice {
    fd: i32,
}

impl SysfsUsbDevice {
    /// 收割一个已完成的 URB(非阻塞;EAGAIN = 未完成)。
    fn reap(&self) -> io::Result<*mut UsbdevfsUrb> {
        let mut reaped: *mut UsbdevfsUrb = core::ptr::null_mut();
        // SAFETY: reaped 指向我们提交过的 URB 指针槽
        let rc = unsafe {
            libc::ioctl(
                self.fd,
                USBDEVFS_REAPURBNDELAY,
                &mut reaped as *mut *mut UsbdevfsUrb,
            )
        };
        if rc < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(reaped)
    }

    /// 提交一个 interrupt URB 并轮询收割到完成/期限。
    ///
    /// 超时前必须先 `USBDEVFS_DISCARDURB` 再 `USBDEVFS_REAPURB` 回收,确保
    /// 内核不会继续持有指向栈上 `urb`/`buffer` 的指针。
    ///
    /// 重枚举竞态(脚本同款):收割报 ENODEV/ENOENT 时设备已带着命令
    /// 消失——按"已发出"成功返回;其余错误原样上抛。
    fn transfer(&self, endpoint: u8, buffer: &mut [u8], timeout: Duration) -> io::Result<usize> {
        let mut urb = UsbdevfsUrb {
            urb_type: URB_TYPE_INTERRUPT,
            endpoint,
            status: 0,
            flags: 0,
            buffer: buffer.as_mut_ptr(),
            buffer_length: buffer.len() as i32,
            actual_length: 0,
            start_frame: 0,
            number_of_packets: 0,
            error_count: 0,
            signr: 0,
            usercontext: core::ptr::null_mut(),
        };
        // SAFETY: urb 是本函数栈上的完整 URB;内核在 reap 前持有它
        let rc = unsafe { libc::ioctl(self.fd, USBDEVFS_SUBMITURB, &mut urb) };
        if rc < 0 {
            return Err(io::Error::last_os_error());
        }
        // 轮询收割(按调用方 timeout 推进)
        let deadline = std::time::Instant::now() + timeout;
        loop {
            match self.reap() {
                Ok(reaped) => {
                    debug_assert_eq!(
                        reaped, &mut urb as *mut UsbdevfsUrb,
                        "usbfs 只 reap 自己的 URB"
                    );
                    break;
                }
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                    let now = std::time::Instant::now();
                    if now >= deadline {
                        // SAFETY: 取消仍在飞行中的 URB 并阻塞收割,防止悬垂指针
                        unsafe { libc::ioctl(self.fd, USBDEVFS_DISCARDURB, &mut urb) };
                        let mut reaped: *mut UsbdevfsUrb = core::ptr::null_mut();
                        unsafe {
                            libc::ioctl(
                                self.fd,
                                USBDEVFS_REAPURB,
                                &mut reaped as *mut *mut UsbdevfsUrb,
                            )
                        };
                        return Err(io::Error::new(
                            io::ErrorKind::TimedOut,
                            format!("URB 在 {timeout:?} 内未完成(设备无响应)"),
                        ));
                    }
                    let remaining_ms = (deadline - now)
                        .as_millis()
                        .clamp(1, REAP_POLL_TIMEOUT_MS)
                        as libc::c_int;
                    let mut pfd = libc::pollfd {
                        fd: self.fd,
                        events: libc::POLLOUT,
                        revents: 0,
                    };
                    // SAFETY: pfd 指向本函数栈上的有效 pollfd,nfds=1;
                    // Linux usbfs 在 URB 完成可收割时唤醒 POLLOUT。
                    let rc = unsafe { libc::poll(&mut pfd, 1, remaining_ms) };
                    if rc < 0 {
                        let poll_err = io::Error::last_os_error();
                        if poll_err.raw_os_error() != Some(libc::EINTR) {
                            return Err(poll_err);
                        }
                    }
                }
                // 设备重枚举中:命令已发出(视为成功),后续传输自然报错
                Err(err)
                    if err.raw_os_error() == Some(libc::ENODEV)
                        || err.raw_os_error() == Some(libc::ENOENT) =>
                {
                    return Ok(buffer.len());
                }
                Err(err) => return Err(err),
            }
        }
        if urb.status != 0 {
            return Err(io::Error::other(format!(
                "URB 完成但带错误状态 {status}",
                status = urb.status
            )));
        }
        Ok(urb.actual_length.max(0) as usize)
    }
}

impl UsbDevice for SysfsUsbDevice {
    fn detach_kernel_driver(&mut self) -> io::Result<()> {
        let ctl = UsbdevfsCtl {
            ifno: IFACE as i32,
            ioctl_code: USBDEVFS_DISCONNECT as i32,
            data: core::ptr::null_mut(),
        };
        // SAFETY: ctl 按内核结构布局构造;data 为 null(无参数子 ioctl)
        let rc = unsafe { libc::ioctl(self.fd, USBDEVFS_IOCTL, &ctl) };
        if rc < 0 {
            let err = io::Error::last_os_error();
            // 没绑内核驱动 = 正常(脚本同款宽限:ENODATA/EINVAL)
            if err.raw_os_error() == Some(libc::ENODATA) || err.raw_os_error() == Some(libc::EINVAL)
            {
                return Ok(());
            }
            return Err(err);
        }
        Ok(())
    }

    fn claim_interface(&mut self) -> io::Result<()> {
        let iface = IFACE;
        // SAFETY: iface 是 u32 参数的按值传递
        let rc = unsafe { libc::ioctl(self.fd, USBDEVFS_CLAIMINTERFACE, &iface) };
        if rc < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    fn write_urb(&mut self, data: &[u8]) -> io::Result<()> {
        let mut buf = [0u8; URB_BUF_LEN];
        if data.len() > buf.len() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("URB 写缓冲超限({} > 64)", data.len()),
            ));
        }
        buf[..data.len()].copy_from_slice(data);
        let n = self.transfer(EP_OUT, &mut buf[..data.len()], WRITE_URB_TIMEOUT)?;
        if n < data.len() {
            return Err(io::Error::other(format!(
                "URB 只写出 {n}/{} 字节",
                data.len()
            )));
        }
        Ok(())
    }

    fn read_urb(&mut self, timeout: Duration) -> io::Result<Vec<u8>> {
        let mut buf = [0u8; URB_BUF_LEN];
        let n = self.transfer(EP_IN, &mut buf, timeout)?;
        Ok(buf[..n].to_vec())
    }
}

impl Drop for SysfsUsbDevice {
    fn drop(&mut self) {
        // 尽力而为:release 失败(设备已走)不影响 close
        let iface = IFACE;
        // SAFETY: 同 claim;忽略返回值
        unsafe { libc::ioctl(self.fd, USBDEVFS_RELEASEINTERFACE, &iface) };
        // SAFETY: fd 归本对象独有,关闭一次
        unsafe { libc::close(self.fd) };
    }
}
