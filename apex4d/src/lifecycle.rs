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

use crate::hid::HidDevice;
use crate::relay::Relay;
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
