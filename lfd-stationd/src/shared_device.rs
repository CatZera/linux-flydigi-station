//! 守护进程共享中继句柄(M4-3 工单 01):中继读与命令事务分时复用同
//! 一个 hidraw fd。
//!
//! CLI 直连(`transport::HidrawTransport`)读写各持一个打开——内核把
//! 每条输入 report 投递到每个打开的 fd。守护进程相反:中继会话只有一
//! 个非阻塞 fd,socket 命令必须借它执行。[`SharedVendor`] 就是这个 fd
//! 的共享宿主:命令路径 [`Self::transport`] 阻塞拿锁(主循环每拍持锁
//! 极短),在锁内把非阻塞读轮询成"等应答";轮询期间读到的非应答帧
//! (普通输入流)被消费丢弃——spec 决策"命令期间中继输入丢弃"
//! (≤秒级,游戏无感)。应答判据与出帧校验复用 CLI 传输的同一份
//! (`transport::reply_matches` / `transport::validate_command_frame`)。

use std::io::{self, Read, Write};
use std::sync::{Arc, Mutex, MutexGuard, TryLockError};
use std::thread;
use std::time::{Duration, Instant};

use crate::hid::HidDevice;
use crate::transport::{CommandTransport, reply_matches, validate_command_frame};

/// 命令应答等待期限(与 CLI 直连传输同款 2s)。
pub const DEFAULT_REPLY_TIMEOUT: Duration = Duration::from_secs(2);
/// 静默设备的轮询间隔(每 2ms 试读一次非阻塞 fd)。
const READ_POLL: Duration = Duration::from_millis(2);
/// hidraw 单次 read 恰一份报文(输入帧 32 字节,64 字节缓冲足够)。
const READ_BUF_LEN: usize = 64;

/// 被整个守护进程共享的 vendor 句柄。
pub struct SharedVendor {
    device: Mutex<Box<dyn HidDevice>>,
}

impl SharedVendor {
    pub fn new(device: Box<dyn HidDevice>) -> Arc<Self> {
        Arc::new(Self {
            device: Mutex::new(device),
        })
    }

    /// 命令路径:阻塞拿锁并在锁上开一个命令传输。
    ///
    /// 锁被主循环的某一拍持有时短等即可;毒锁(命令线程曾 panic)按
    /// 数据可用处理——守护进程不该因一次命令 panic 而失去设备。
    pub fn transport(&self, timeout: Duration) -> SharedVendorTransport<'_> {
        SharedVendorTransport {
            vendor: self.lock_recover(),
            timeout,
            poll: READ_POLL,
        }
    }

    /// 中继拍:非阻塞试拿锁。`None` = 命令通道正持有句柄,本拍跳过。
    /// 毒锁同样按数据可用恢复(见 [`Self::lock_recover`])。
    pub(crate) fn try_lock_recover(&self) -> Option<MutexGuard<'_, Box<dyn HidDevice>>> {
        match self.device.try_lock() {
            Ok(guard) => Some(guard),
            Err(TryLockError::Poisoned(poisoned)) => Some(poisoned.into_inner()),
            Err(TryLockError::WouldBlock) => None,
        }
    }

    /// 阻塞拿锁;毒锁(命令线程曾 panic)按数据可用恢复——守护进程
    /// 不该因一次命令 panic 而失去设备。
    pub(crate) fn lock_recover(&self) -> MutexGuard<'_, Box<dyn HidDevice>> {
        self.device
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// 共享句柄上的一次命令会话:存活期间持有锁(整条命令 = 一次互斥,
/// blob 分块写的中途不给中继抢走 ack)。
pub struct SharedVendorTransport<'a> {
    vendor: MutexGuard<'a, Box<dyn HidDevice>>,
    timeout: Duration,
    poll: Duration,
}

impl CommandTransport for SharedVendorTransport<'_> {
    fn transact(&mut self, command: &[u8]) -> io::Result<Vec<u8>> {
        self.write_frame(command)?;
        self.wait_for(&format!("命令 {:#04x}", command[1]), |frame| {
            reply_matches(command, frame)
        })
    }

    fn drain_pending(&mut self) {
        // 非阻塞排空:把当前可读的帧全部读走丢弃(EOF/静默/拔线即止,
        // 尽力而为——drain 是防护动作,不该报错)
        let mut buf = [0u8; READ_BUF_LEN];
        loop {
            match self.vendor.read(&mut buf) {
                Ok(0) | Err(_) => return,
                Ok(_) => {} // 丢弃一帧,继续
            }
        }
    }

    fn wait_reply(&mut self, cmd: u8) -> io::Result<Vec<u8>> {
        self.wait_for(&format!("parcel 回显 {cmd:#04x}"), |frame| {
            lfd_station_protocol::command::command_echo(frame) == Some(cmd)
        })
    }

    fn send(&mut self, command: &[u8]) -> io::Result<()> {
        self.write_frame(command).map(|_| ())
    }

    fn transact_payload_echo(&mut self, command: &[u8], echo: &[u8]) -> io::Result<Vec<u8>> {
        self.write_frame(command)?;
        self.wait_for(&format!("payload 回显 {echo:02x?}"), |frame| {
            lfd_station_protocol::command::is_payload_echo(frame, echo)
        })
    }
}

impl SharedVendorTransport<'_> {
    /// 校验并写出一条命令帧(判据与 CLI 直连传输共用)。
    fn write_frame(&mut self, command: &[u8]) -> io::Result<()> {
        validate_command_frame(command)?;
        self.vendor.write_all(command)?;
        self.vendor.flush()
    }

    /// 轮询读直到某帧被 `matches` 判为应答;其余帧消费丢弃(中继输入
    /// 在命令期间的本义);静默到期限则 `TimedOut`。
    fn wait_for(&mut self, what: &str, matches: impl Fn(&[u8]) -> bool) -> io::Result<Vec<u8>> {
        let deadline = Instant::now() + self.timeout;
        let mut buf = [0u8; READ_BUF_LEN];
        loop {
            if Instant::now() >= deadline {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    format!("设备在 {:?} 内未应答({what})", self.timeout),
                ));
            }
            match self.vendor.read(&mut buf) {
                Ok(0) => {
                    return Err(io::Error::new(
                        io::ErrorKind::NotConnected,
                        "设备输入流已关闭(手柄被拔出?)",
                    ));
                }
                Ok(n) => {
                    if matches(&buf[..n]) {
                        return Ok(buf[..n].to_vec());
                    }
                    // 普通输入帧或别的命令的应答:丢弃,继续等
                }
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                    thread::sleep(self.poll);
                }
                Err(err) => return Err(err),
            }
        }
    }
}
