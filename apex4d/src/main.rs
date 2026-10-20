//! `apex4d` 守护进程入口:发现 Apex 4 vendor 接口,创建虚拟
//! DualSense Edge 并中继基础输入(按钮/摇杆/线性扳机/Home)。
//!
//! 节拍在这里:监听循环只在插拔变更时报告(手柄不在安静等待),
//! 中继会话以非阻塞轮询驱动——vendor 读、uhid 事件、feature 应答
//! 在同一拍内完成;拔线(读错误)即结束会话、销毁虚拟设备,回到
//! 监听。完整的拔插/睡眠恢复见工单 07。
//!
//! 启动参数(工单 08):默认确保 environment.d 的 SDL 隐身在位
//! (自愈:被删掉后服务一重启就回来),`--no-hide` 改为移除它。

use std::fs::File;
use std::io;
use std::process::ExitCode;
use std::thread;
use std::time::Duration;

use apex4d::cli::{self, Options};
use apex4d::hide;
use apex4d::install;
use apex4d::monitor::{Monitor, MonitorEvent};
use apex4d::relay::Relay;
use apex4d::sysfs::SysfsHidrawSource;
use apex4d::uhid_dev::DevUhidBackend;

/// 无手柄/在位未变时的轮询间隔。发现逻辑不假设设备速率,这个间隔
/// 只影响插拔响应,不影响正确性。
const POLL_INTERVAL: Duration = Duration::from_secs(2);
/// 中继会话一拍的间隔:足够跟上 1000 Hz 输入流,又不忙转。
const RELAY_TICK: Duration = Duration::from_micros(500);

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let options = match cli::parse_args(&args) {
        Ok(options) if options.help => {
            print_usage();
            return ExitCode::SUCCESS;
        }
        Ok(options) => options,
        Err(message) => {
            eprintln!("apex4d: {message}");
            print_usage();
            return ExitCode::from(2);
        }
    };
    apply_hide_option(&options);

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
fn run_relay_session(mut vendor: File, backend: &DevUhidBackend) -> io::Result<()> {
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

/// 按启动选项管理 SDL 隐身(工单 08):默认写 environment.d 的 ignore
/// hint,`--no-hide` 移除。失败只警告不退出——中继本体重于隐身配置,
/// 手柄不在/无权限都不该让服务崩(自启场景)。
fn apply_hide_option(options: &Options) {
    let dir = match install::default_config_home() {
        Ok(config_home) => config_home.join("environment.d"),
        Err(err) => {
            eprintln!("apex4d: 无法确定配置目录(跳过隐身管理):{err}");
            return;
        }
    };
    let result = if options.hide {
        hide::ensure_hidden(&dir).map(|path| {
            format!(
                "apex4d: SDL 隐身在位:{}(只对之后启动的进程生效,Steam 需重启)",
                path.display()
            )
        })
    } else {
        hide::ensure_visible(&dir).map(|()| {
            format!(
                "apex4d: --no-hide:已移除 SDL 隐身({}),重启 Steam 后物理手柄对游戏可见",
                dir.join(hide::CONF_NAME).display()
            )
        })
    };
    match result {
        Ok(message) => println!("{message}"),
        Err(err) => eprintln!("apex4d: 隐身配置失败(继续运行中继):{err}"),
    }
}

fn print_usage() {
    println!(
        "apex4d {} —— Flydigi Apex 4 守护进程(虚拟 DualSense Edge 中继)

用法:apex4d [--no-hide]

  --no-hide   不隐藏物理手柄:移除 environment.d 的 SDL ignore hint,
              重启 Steam 后物理手柄重新可见(调试物理手柄用)。
              默认隐藏:游戏只看到虚拟 DualSense Edge,无双重输入;
              systemd 用户服务见 `apex4ctl install`。",
        env!("CARGO_PKG_VERSION")
    );
}
