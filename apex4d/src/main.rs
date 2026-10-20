//! `apex4d` 守护进程入口:发现 Apex 4 vendor 接口,创建虚拟
//! DualSense Edge 并中继基础输入(按钮/摇杆/线性扳机/Home)。
//!
//! 节拍在这里:监听循环只在插拔变更时报告(手柄不在安静等待),
//! 中继会话以非阻塞轮询驱动——vendor 读、uhid 事件、feature 应答
//! 在同一拍内完成;拔线(读错误)即结束会话、销毁虚拟设备,回到
//! 监听。完整的拔插/睡眠恢复见工单 07。

use std::io;
use std::thread;
use std::time::Duration;

use apex4d::hid::{HidDevice, HidrawSource};
use apex4d::monitor::{Monitor, MonitorEvent};
use apex4d::relay::Relay;
use apex4d::sysfs::SysfsHidrawSource;
use apex4d::uhid_dev::DevUhidBackend;

/// 无手柄/在位未变时的轮询间隔。发现逻辑不假设设备速率,这个间隔
/// 只影响插拔响应,不影响正确性。
const POLL_INTERVAL: Duration = Duration::from_secs(2);
/// 中继会话一拍的间隔:足够跟上 1000 Hz 输入流,又不忙转。
const RELAY_TICK: Duration = Duration::from_micros(500);

fn main() {
    let source = SysfsHidrawSource::new();
    let backend = DevUhidBackend::new();
    let mut monitor = Monitor::new();

    println!(
        "apex4d {}:等待 Flydigi Apex 4(DInput vendor 接口,描述符前缀 06 a0 ff)",
        env!("CARGO_PKG_VERSION")
    );

    loop {
        match monitor.poll(&source) {
            Some(MonitorEvent::Appeared { node }) => {
                println!(
                    "apex4d: 找到 Apex 4 vendor 接口:{}(描述符 {} 字节)",
                    node.dev_path.display(),
                    node.report_descriptor.len()
                );
                match source.open_nonblocking(&node) {
                    Ok(vendor) => {
                        let outcome = run_relay_session(vendor, &backend);
                        if let Err(err) = &outcome {
                            eprintln!("apex4d: 中继会话结束:{err}");
                        }
                        // 会话结束(拔线/错误)后重置监测状态,下一轮重新接入
                        monitor = Monitor::new();
                    }
                    // udev 未授权等:报告后回到监听,不崩(手柄不在是常态)
                    Err(err) => eprintln!("apex4d: 打开 {} 失败:{err}", node.dev_path.display()),
                }
            }
            Some(MonitorEvent::Disappeared) => {
                println!("apex4d: 设备已移除,继续等待");
            }
            None => {} // 在位未变或手柄不在:安静
        }
        thread::sleep(POLL_INTERVAL);
    }
}

/// 一个中继会话:持有一条 vendor 非阻塞读 + 一台虚拟 DualSense Edge,
/// 直到设备流关闭或读错误(拔线、开关机),结束时销毁虚拟设备。
///
/// 上电初期"先应答命令、数秒后才开始流式"的窗口由 Relay 内部容忍:
/// 命令应答帧安静跳过,流式开始前会话空转、不误报。
fn run_relay_session(mut vendor: Box<dyn HidDevice>, backend: &DevUhidBackend) -> io::Result<()> {
    let mut relay = Relay::new(backend)?; // /dev/uhid 缺失/无权限:给人话的错误
    println!("apex4d: 虚拟 DualSense Edge 已创建(/dev/uhid),等待 hid-playstation 绑定");

    let outcome = loop {
        match relay.drain_vendor(&mut vendor) {
            Ok(true) => {}
            // Ok(false)= 读端关闭;Err = 拔线(ENODEV)等——都结束会话
            otherwise => break otherwise.map(|_| ()),
        }
        relay.pump_uhid(&mut vendor)?;
        thread::sleep(RELAY_TICK);
    };

    relay.destroy();
    println!("apex4d: 中继会话结束,虚拟设备已销毁");
    outcome
}
