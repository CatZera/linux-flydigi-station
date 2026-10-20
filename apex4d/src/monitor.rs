//! 监听循环:把"每次轮询的发现结果"折叠成只在变更时出现的边界事件。
//!
//! 手柄不在是常态:持续安静、不刷错误;插上报告一次、在位期间安静、
//! 拔掉报告一次移除。状态只有"当前在位的节点名",进程重启或重复
//! 轮询都不产生残留。

use crate::discovery::discover;
use crate::hid::{HidrawNode, HidrawSource};

/// 一次轮询产生的边界事件(只在设备状态变更时出现)。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MonitorEvent {
    /// 手柄出现(或在位节点号变化后重新出现),携带命中的节点。
    Appeared { node: HidrawNode },
    /// 手柄移除(或节点打不开,如权限被收回)。
    Disappeared,
}

/// 折叠轮询结果的状态机。无时间概念——main 负责节拍,这里只做判断,
/// 因此可以完全脱离真实时间测试。
pub struct Monitor {
    present: Option<String>,
}

impl Monitor {
    pub fn new() -> Self {
        Self { present: None }
    }

    /// 轮询一次。返回 `Some` 表示状态发生了变更(需要报告);
    /// `None` 表示无变化——调用方保持安静。
    pub fn poll(&mut self, source: &dyn HidrawSource) -> Option<MonitorEvent> {
        match discover(source) {
            Some(found) => {
                if self.present.as_deref() == Some(found.node.name.as_str()) {
                    None // 在位未变:安静
                } else {
                    self.present = Some(found.node.name.clone());
                    Some(MonitorEvent::Appeared { node: found.node })
                }
            }
            None => {
                if self.present.take().is_some() {
                    Some(MonitorEvent::Disappeared)
                } else {
                    None // 一直不在:安静
                }
            }
        }
    }
}

impl Default for Monitor {
    fn default() -> Self {
        Self::new()
    }
}
