//! Apex 4 DInput vendor 接口发现:遍历 hidraw 集合,以前缀 `06 a0 ff` 命中。

use lfd_station_protocol::discovery::is_dinput_vendor_descriptor;

use crate::hid::{HidDevice, HidrawNode, HidrawSource};

/// 一次成功发现的全部产物:命中的节点与已打开读写的句柄。
pub struct DiscoveredDevice {
    pub node: HidrawNode,
    pub device: Box<dyn HidDevice>,
}

impl DiscoveredDevice {
    /// 命中节点的 /dev 路径(报告与日志用)。
    pub fn dev_path(&self) -> &std::path::Path {
        &self.node.dev_path
    }
}

/// 仅按报表描述符前缀 `06 a0 ff` 筛选并排序 DInput vendor 节点，不触发任何 `open()`。
pub fn find_dinput_vendors(source: &dyn HidrawSource) -> Vec<HidrawNode> {
    let mut candidates: Vec<HidrawNode> = source
        .nodes()
        .into_iter()
        .filter(|node| is_dinput_vendor_descriptor(&node.report_descriptor))
        .collect();
    candidates.sort_by(|a, b| node_order_key(&a.name).cmp(&node_order_key(&b.name)));
    candidates
}

/// 在一个 hidraw 集合里找出 Apex 4 的 DInput vendor 接口并打开读写。
///
/// - 匹配只看报表描述符前缀 `06 a0 ff`(协议事实,见 lfd-station-protocol);
/// - 多个命中(有线 + 底座同时在线)时按节点号数值序取最小,结果确定;
/// - 打不开的命中节点(典型:udev 未授权,EACCES)安静跳过;
/// - 找不到时返回 `None`,不报错——手柄不在是常态,不是异常。
///
/// 每次调用都重新枚举、重新打开,无任何缓存与残留状态(幂等)。
pub fn discover(source: &dyn HidrawSource) -> Option<DiscoveredDevice> {
    for node in find_dinput_vendors(source) {
        match source.open(&node) {
            Ok(device) => {
                // 读写都验证过才视为打开成功(命令通道与输入流共用节点)
                return Some(DiscoveredDevice { node, device });
            }
            // 安静跳过:udev 规则未装时这是预期路径,不是错误
            Err(_) => continue,
        }
    }
    None
}

/// 节点排序键:先按 `hidraw` 后缀的数值(hidraw2 < hidraw10),
/// 无数值的名字按字典序垫底。保证多设备时选择确定、跨运行一致。
fn node_order_key(name: &str) -> (u32, &str) {
    match name
        .strip_prefix("hidraw")
        .and_then(|n| n.parse::<u32>().ok())
    {
        Some(number) => (number, name),
        None => (u32::MAX, name),
    }
}
