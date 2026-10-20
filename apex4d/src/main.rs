//! `apex4d` 守护进程入口:发现 Apex 4 vendor 接口并监听插拔。
//!
//! 节拍在这里,判断在 [`Monitor`](apex4d::monitor);输出只在状态变更时
//! 产生一行——手柄不在时进程安静空转等待,插上自动接入。

use std::thread;
use std::time::Duration;

use apex4d::monitor::{Monitor, MonitorEvent};
use apex4d::sysfs::SysfsHidrawSource;

/// 无手柄/在位未变时的轮询间隔。发现逻辑不假设设备速率,这个间隔
/// 只影响插拔响应,不影响正确性。
const POLL_INTERVAL: Duration = Duration::from_secs(2);

fn main() {
    let source = SysfsHidrawSource::new();
    let mut monitor = Monitor::new();

    println!(
        "apex4d {}:等待 Flydigi Apex 4(DInput vendor 接口,描述符前缀 06 a0 ff)",
        env!("CARGO_PKG_VERSION")
    );

    loop {
        match monitor.poll(&source) {
            Some(MonitorEvent::Appeared { node }) => println!(
                "apex4d: 找到 Apex 4 vendor 接口:{}(描述符 {} 字节,已打开读写)",
                node.dev_path.display(),
                node.report_descriptor.len()
            ),
            Some(MonitorEvent::Disappeared) => {
                println!("apex4d: 设备已移除,继续等待");
            }
            None => {} // 在位未变或手柄不在:安静
        }
        thread::sleep(POLL_INTERVAL);
    }
}
