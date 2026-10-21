//! 生命周期(工单 07):中继会话与守护进程的存活状态机。
//!
//! 在位判定只有三种读结果,没有超时判离线:
//!
//! - `WouldBlock` = 空闲流的常态——上电初期"先应答命令、数秒后才开始
//!   流式"的窗口、dongle 上 pad 关机后的长静默、以及流自身的偶然停顿
//!   (曾实测静默数分钟后自行恢复)全在这一类里,会话照常空转等待;
//! - `Ok(0)`(EOF)= 内核关闭读端,会话结束;
//! - 读错误(拔线/开关机后的 `ENODEV` 等)= 会话结束,错误上抛供日志。
//!
//! 会话结束的拆台顺序固定:**先 [`Relay::stop_rumble`] 写 `05 0F 00 00`
//! 清掉马达电平,再 [`Relay::destroy`] 销毁虚拟设备**——手柄会保持最后
//! 收到的震动电平,反了顺序或漏掉停震都会留下活得比会话久的震动。
//! 拆台幂等:结束后的 tick/shutdown 是空操作,不会重复停震、重复销毁。

use std::io;
use std::io::{Read, Write};
use std::sync::Arc;

use crate::hid::{HidDevice, HidrawNode, HidrawSource};
use crate::ipc::DeviceSlot;
use crate::monitor::{Monitor, MonitorEvent};
use crate::relay::Relay;
use crate::shared_device::SharedVendor;
use crate::status::DaemonStatus;
use crate::uhid::UhidBackend;

/// 一个中继会话:一台虚拟 DualSense Edge 对一条 vendor 非阻塞读。
///
/// 会话由调用方按拍驱动([`Self::tick`]),因此"睡眠→唤醒、拔插、
/// 开关机"的事件序列都能用假件脚本在接缝上重放(见 tests/lifecycle.rs)。
pub struct Session {
    relay: Relay,
    finished: bool,
}

impl Session {
    /// 建立会话:创建虚拟 DualSense Edge(`/dev/uhid` 缺失/无权限时
    /// 返回带人话的错误,不 panic)。
    pub fn start(backend: &dyn UhidBackend) -> io::Result<Self> {
        Ok(Self {
            relay: Relay::new(backend)?,
            finished: false,
        })
    }

    /// 会话是否已结束(拆台已完成)。
    pub fn is_finished(&self) -> bool {
        self.finished
    }

    /// 推一拍:先排空 vendor 读(输入中继),再泵 uhid 事件
    /// (feature 应答、rumble 转发)。
    ///
    /// `Ok(true)` = 会话继续(含静默窗口);`Ok(false)` = 正常结束
    /// (EOF,拆台已完成);`Err` = 异常结束(拔线等,拆台已完成,
    /// 错误仅供调用方记日志)。
    pub fn tick(&mut self, vendor: &mut dyn HidDevice) -> io::Result<bool> {
        if self.finished {
            return Ok(false);
        }
        let outcome = self.relay.drain_vendor(vendor);
        match outcome {
            // 读尽 = 本拍结束、会话继续(空闲流的常态)
            Ok(true) => {}
            // EOF / 读错误:结束。先拆台再上抛,保证无残留
            otherwise => {
                self.teardown(vendor);
                return otherwise.map(|_| false);
            }
        }
        match self.relay.pump_uhid(vendor) {
            Ok(()) => Ok(true),
            // uhid 侧写失败(虚拟设备已死):同样拆台结束
            Err(err) => {
                self.teardown(vendor);
                Err(err)
            }
        }
    }

    /// 外部请求结束(SIGTERM/SIGINT 路径):立即拆台。
    pub fn shutdown(&mut self, vendor: &mut dyn HidDevice) {
        self.teardown(vendor);
    }

    /// 拆台(幂等):先停震、后销毁。
    fn teardown(&mut self, vendor: &mut dyn HidDevice) {
        if self.finished {
            return;
        }
        // 尽力而为:设备已走(ENODEV)时写失败是预期,不影响销毁
        let _ = self.relay.stop_rumble(vendor);
        self.relay.destroy();
        self.finished = true;
    }
}

/// 守护进程一拍内发生的边界事件(供主循环记日志;`None` = 安静)。
#[derive(Debug)]
pub enum LifecycleEvent {
    /// 手柄接入:vendor 节点已打开、虚拟 DualSense Edge 已创建。
    Attached { node: String },
    /// 会话结束,拆台已完成(停震 + 销毁);`error` 是结束原因
    /// (拔线的 `ENODEV` 等),仅供日志。
    SessionEnded { error: Option<io::Error> },
    /// 节点已命中但打开失败(权限、拔插竞态):保持空闲,下一拍重试。
    OpenFailed { node: String, error: io::Error },
    /// 虚拟设备创建失败(`/dev/uhid` 缺失或无权限):保持空闲,重试。
    VirtualDeviceFailed { error: io::Error },
}

/// `io::Error` 没有逐字段相等:按 kind + 原始错误码比较,够断言用。
fn io_error_same(a: &io::Error, b: &io::Error) -> bool {
    a.kind() == b.kind() && a.raw_os_error() == b.raw_os_error()
}

fn io_errors_equal(a: &Option<io::Error>, b: &Option<io::Error>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => io_error_same(a, b),
        _ => false,
    }
}

impl PartialEq for LifecycleEvent {
    fn eq(&self, other: &Self) -> bool {
        use LifecycleEvent::*;
        match (self, other) {
            (Attached { node: a }, Attached { node: b }) => a == b,
            (SessionEnded { error: a }, SessionEnded { error: b }) => io_errors_equal(a, b),
            (OpenFailed { node: na, error: a }, OpenFailed { node: nb, error: b }) => {
                na == nb && io_error_same(a, b)
            }
            (VirtualDeviceFailed { error: a }, VirtualDeviceFailed { error: b }) => {
                io_error_same(a, b)
            }
            _ => false,
        }
    }
}

/// 守护进程监督者:把 [`Monitor`] 的插拔边界与 [`Session`] 的会话生命周期
/// 接成"发现 → 会话 → 拆台 → 再等"的循环。
///
/// 恢复语义(拔插/睡眠唤醒/开关机的共同骨架):会话在 vendor 读关闭或
/// 读错误时结束并干净拆台;监听状态随会话结束重置——重枚举的节点号可能
/// 变(hidraw5 → hidraw7)也可能复用原名,**两种都必须重新接入**,否则
/// 同名重枚举会被"在位未变"吞掉、守护进程僵死。接入路径上的失败
/// (打开失败、/dev/uhid 不可用)同样重置监听以便下一拍重试,期间
/// 安静等待——手柄不在是常态,不是错误。
///
/// M4-3:vendor 句柄入 [`SharedVendor`] 与 socket 命令分时复用;会话
/// 起止与每帧输入经 [`DaemonStatus`] 观测出去(状态快照的计数与缓存)。
pub struct Supervisor<'a> {
    source: &'a dyn HidrawSource,
    backend: &'a dyn UhidBackend,
    monitor: Monitor,
    session: Option<Session>,
    vendor: Option<Arc<SharedVendor>>,
    status: Arc<dyn DaemonStatus>,
    devices: Arc<DeviceSlot>,
}

impl<'a> Supervisor<'a> {
    pub fn new(
        source: &'a dyn HidrawSource,
        backend: &'a dyn UhidBackend,
        status: Arc<dyn DaemonStatus>,
        devices: Arc<DeviceSlot>,
    ) -> Self {
        Self {
            source,
            backend,
            monitor: Monitor::new(),
            session: None,
            vendor: None,
            status,
            devices,
        }
    }

    /// 是否空闲(无会话):主循环据此选轮询间隔(空闲慢、会话快)。
    pub fn idle(&self) -> bool {
        self.session.is_none()
    }

    /// 推一拍。会话中驱动会话(不轮询 sysfs,拔线由读错误告知);
    /// 空闲时轮询监听。`shutdown = true`(SIGTERM/SIGINT)时立即拆台。
    pub fn tick(&mut self, shutdown: bool) -> Option<LifecycleEvent> {
        if shutdown {
            let (session, vendor) = (self.session.take(), self.vendor.take());
            if let (Some(mut session), Some(shared)) = (session, vendor) {
                let mut guard = shared.lock_recover();
                session.shutdown(guard.as_mut());
                drop(guard);
                self.monitor = Monitor::new();
                self.status.session_detached();
                self.devices.take();
                return Some(LifecycleEvent::SessionEnded { error: None });
            }
            return None;
        }
        if self.session.is_some() {
            let shared = Arc::clone(self.vendor.as_ref().expect("会话存在则句柄必在"));
            // 命令通道正持有句柄:整拍跳过(命令期间中继输入丢弃的
            // 读侧半边——帧由命令传输消费或留在内核队列,中继不碰)
            let mut guard = shared.try_lock_recover()?;
            let Some(session) = self.session.as_mut() else {
                unreachable!("会话存在已核验");
            };
            let mut tap = TapVendor {
                inner: guard.as_mut(),
                sink: self.status.as_ref(),
            };
            let outcome = session.tick(&mut tap);
            drop(guard);
            return match outcome {
                Ok(true) => None, // 本拍完成,安静
                Ok(false) => {
                    self.detach();
                    Some(LifecycleEvent::SessionEnded { error: None })
                }
                Err(err) => {
                    self.detach();
                    Some(LifecycleEvent::SessionEnded { error: Some(err) })
                }
            };
        }
        match self.monitor.poll(self.source) {
            Some(MonitorEvent::Appeared { node }) => self.attach(node),
            // 空闲期移除:监听已安静处理,无事可做
            Some(MonitorEvent::Disappeared) | None => None,
        }
    }

    /// 接入:打开 vendor 节点、创建虚拟设备。任一步失败都重置监听,
    /// 让下一拍重新走发现(重试节流由主循环的轮询间隔决定)。
    fn attach(&mut self, node: HidrawNode) -> Option<LifecycleEvent> {
        let vendor = match self.source.open_nonblocking(&node) {
            Ok(vendor) => vendor,
            Err(error) => {
                self.monitor = Monitor::new();
                return Some(LifecycleEvent::OpenFailed {
                    node: node.name,
                    error,
                });
            }
        };
        let shared = SharedVendor::new(vendor);
        match Session::start(self.backend) {
            Ok(session) => {
                self.session = Some(session);
                self.vendor = Some(Arc::clone(&shared));
                self.devices.install_shared(shared);
                self.status.session_attached();
                Some(LifecycleEvent::Attached { node: node.name })
            }
            Err(error) => {
                self.monitor = Monitor::new();
                Some(LifecycleEvent::VirtualDeviceFailed { error })
            }
        }
    }

    /// 会话已由 [`Session`] 拆台完毕:丢弃句柄、重置监听,并通知状态核
    /// (info 缓存清零)与设备登记处(命令路径不再接新命令)。
    fn detach(&mut self) {
        self.session = None;
        self.vendor = None;
        self.monitor = Monitor::new();
        self.status.session_detached();
        self.devices.take();
    }
}

/// 中继拍的观测包装:每读回一帧 vendor 输入记进状态核(报文率计数)。
/// 写路径(rumble 转发等)原样透传,不计数。
struct TapVendor<'a, 's> {
    inner: &'a mut dyn HidDevice,
    sink: &'s dyn DaemonStatus,
}

impl Read for TapVendor<'_, '_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        if n > 0 {
            self.sink.input_frame();
        }
        Ok(n)
    }
}

impl Write for TapVendor<'_, '_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.inner.write(buf)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}
