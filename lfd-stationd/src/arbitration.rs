//! 设备属主仲裁:CLI 与守护进程对物理设备命令通道的独占约定。
//!
//! hidraw 不强制独占打开,而命令应答混在输入流里、多帧 blob 传输
//! (config/LED 读写)更不容许两条并发命令流交错——同一时刻只允许
//! 一个进程"持有"设备做命令事务。机制:对约定锁文件
//! `flock(LOCK_EX | LOCK_NB)`:
//!
//! - 申请失败立刻返回 [`io::ErrorKind::WouldBlock`](std::io::ErrorKind),
//!   绝不阻塞等待;
//! - 锁挂在打开的文件描述上,进程退出(哪怕崩溃)内核即释放,
//!   不存在陈旧锁文件问题;
//! - 是建议锁:不配合的第三方进程不受影响(见 docs/arbitration.md)。
//!
//! 锁文件路径:默认 `$XDG_RUNTIME_DIR/lfd-stationd.device.lock`(systemd
//! 用户会话的 per-user tmpfs),无 XDG_RUNTIME_DIR 时退到
//! `/tmp/lfd-stationd-device-<uid>.lock`。

use std::fs::{File, OpenOptions};
use std::io;
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};

/// 一次成功的设备属主申请:持有期间其他进程的申请立刻失败,
/// [`Drop`] 时释放。不做任何事——它只是一把锁。
#[derive(Debug)]
pub struct DeviceClaim {
    // 保持在字段里:fd 关闭即释放锁
    _file: File,
}

impl DeviceClaim {
    /// 按默认锁文件路径申请设备属主。
    pub fn try_claim() -> io::Result<Self> {
        Self::try_claim_at(default_lock_path())
    }

    /// 对指定锁文件申请属主(测试注入路径用)。
    ///
    /// 锁文件本身无害:创建即申请,不需要任何目录结构上的承诺;
    /// 被别的持有人占着时返回 [`io::ErrorKind::WouldBlock`]。
    pub fn try_claim_at(path: impl AsRef<Path>) -> io::Result<Self> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?;
        // SAFETY: flock 对任意已打开 fd 都是安全的
        let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
        if rc != 0 {
            let err = io::Error::last_os_error();
            // EWOULDBLOCK = 已有人持有:翻译成稳定语义供调用方判断
            return Err(if err.raw_os_error() == Some(libc::EWOULDBLOCK) {
                io::Error::new(
                    io::ErrorKind::WouldBlock,
                    "设备命令通道正由另一进程持有(如 lfd-stationd 守护进程)",
                )
            } else {
                err
            });
        }
        Ok(DeviceClaim { _file: file })
    }
}

/// 默认锁文件路径:优先 XDG_RUNTIME_DIR,退到 /tmp + uid 隔离。
fn default_lock_path() -> PathBuf {
    match std::env::var_os("XDG_RUNTIME_DIR") {
        Some(dir) => PathBuf::from(dir).join("lfd-stationd.device.lock"),
        None => {
            let uid = unsafe { libc::getuid() };
            PathBuf::from(format!("/tmp/lfd-stationd-device-{uid}.lock"))
        }
    }
}
