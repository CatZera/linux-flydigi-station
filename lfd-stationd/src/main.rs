//! `lfd-stationd` 守护进程入口:设备属主仲裁 + 生命周期监督者 + 信号收尾。
//!
//! 节拍在这里,状态机在 [`lfd_stationd::lifecycle`]:空闲时每 2 s 轮询插拔
//! (手柄不在安静等待),会话中每 500 µs 一拍(vendor 读、uhid 事件、
//! feature 应答同拍完成)。拔线/开关机/睡眠唤醒由会话读错误驱动自动
//! 恢复;SIGTERM/SIGINT 经信号旗标走同一条拆台路径——先向手柄写
//! `05 0F 00 00` 停震,再销毁虚拟设备(顺序与幂等由接缝测试钉死)。
//!
//! 启动参数(工单 08):默认确保 environment.d 的 SDL 隐身在位
//! (自愈:被删掉后服务一重启就回来),`--no-hide` 改为移除它。

use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use lfd_stationd::arbitration::DeviceClaim;
use lfd_stationd::cli::{self, Options};
use lfd_stationd::hide;
use lfd_station_device::install;
use lfd_stationd::ipc::{self, DaemonIpc};
use lfd_stationd::lifecycle::{LifecycleEvent, Supervisor};
use lfd_stationd::status::{DaemonStatus, RealClock, StatusCore};
use lfd_stationd::sysfs::SysfsHidrawSource;
use lfd_stationd::uhid_dev::DevUhidBackend;

/// 无手柄/在位未变时的轮询间隔。发现逻辑不假设设备速率,这个间隔
/// 只影响插拔响应,不影响正确性。
const POLL_INTERVAL: Duration = Duration::from_secs(2);
/// 中继会话一拍的间隔:足够跟上 1000 Hz 输入流,又不忙转。
const RELAY_TICK: Duration = Duration::from_micros(500);

/// 停机请求旗标:信号处理器里只做一次原子写(async-signal-safe),
/// 主循环每拍读取,走正常拆台路径。
static SHUTDOWN: AtomicBool = AtomicBool::new(false);

extern "C" fn on_shutdown_signal(_signal: libc::c_int) {
    SHUTDOWN.store(true, Ordering::Relaxed);
}

/// 把 SIGTERM/SIGINT 转成停机旗标:systemd 停服务发 SIGTERM,默认
/// 行为直接杀进程、跳过一切收尾——震动会留在手柄里活得比会话久
/// (参考实现为此把 SIGTERM 转成异常,这里转成旗标,语义相同)。
fn install_shutdown_signals() {
    let handler = on_shutdown_signal as extern "C" fn(libc::c_int) as libc::sighandler_t;
    // SAFETY: 标准信号注册;处理器只做一次原子写
    unsafe {
        libc::signal(libc::SIGTERM, handler);
        libc::signal(libc::SIGINT, handler);
    }
}

fn main() -> ExitCode {
    // 启动参数(工单 08):默认隐身物理手柄,--no-hide 撤销
    let args: Vec<String> = std::env::args().skip(1).collect();
    let options = match cli::parse_args(&args) {
        Ok(options) if options.help => {
            print_usage();
            return ExitCode::SUCCESS;
        }
        Ok(options) => options,
        Err(message) => {
            eprintln!("lfd-stationd: {message}");
            print_usage();
            return ExitCode::from(2);
        }
    };
    apply_hide_option(&options);

    // 设备属主仲裁(docs/arbitration.md):拿不到就让人话退出,
    // 不与 CLI/另一实例争抢命令通道
    let _claim = match DeviceClaim::try_claim() {
        Ok(claim) => claim,
        Err(err) => {
            eprintln!(
                "lfd-stationd: 无法获得设备属主({err});另一个 lfd-stationd/lfd-stationctl 正持有命令通道"
            );
            std::process::exit(1);
        }
    };
    install_shutdown_signals();

    let source = SysfsHidrawSource::new();
    let backend = DevUhidBackend::new();

    // 状态/命令 socket(M4-3 工单 01):随守护进程生命周期起停;
    // 起不来只降级面板可用性,中继照跑。
    let core = StatusCore::new(Box::new(RealClock::default()));
    let devices = Arc::new(ipc::DeviceSlot::new());
    let daemon_ipc = DaemonIpc::with_devices(Arc::clone(&core), Arc::clone(&devices));
    let ipc_shutdown = Arc::new(AtomicBool::new(false));
    let ipc_thread = start_ipc_socket(daemon_ipc, Arc::clone(&ipc_shutdown));

    let mut supervisor = Supervisor::new(
        &source,
        &backend,
        Arc::clone(&core) as Arc<dyn DaemonStatus>,
        devices,
    );

    println!(
        "lfd-stationd {}:等待 Flydigi Apex 4(DInput vendor 接口,描述符前缀 06 a0 ff)",
        env!("CARGO_PKG_VERSION")
    );

    loop {
        let shutdown = SHUTDOWN.load(Ordering::Relaxed);
        if let Some(event) = supervisor.tick(shutdown) {
            report(event);
        }
        if shutdown && supervisor.idle() {
            break;
        }
        thread::sleep(if supervisor.idle() {
            POLL_INTERVAL
        } else {
            RELAY_TICK
        });
    }
    // 主循环已尽:先停 socket(清理 socket 文件),再退出
    ipc_shutdown.store(true, Ordering::Relaxed);
    if let Some(handle) = ipc_thread {
        let _ = handle.join();
    }
    println!("lfd-stationd: 已退出(震动已清零、虚拟设备已销毁)");
    ExitCode::SUCCESS
}

/// 起 socket 服务线程;失败(目录缺权限等)返回 `None` 并告警——
/// 中继本体重于状态面板,socket 起不来不该挡住守护进程。
fn start_ipc_socket(
    handler: DaemonIpc,
    shutdown: Arc<AtomicBool>,
) -> Option<thread::JoinHandle<()>> {
    let path = ipc::socket_path();
    match thread::Builder::new()
        .name("lfd-stationd-ipc".into())
        .spawn(move || {
            if let Err(err) = ipc::serve(&path, Arc::new(handler), shutdown) {
                eprintln!("lfd-stationd: 状态 socket 无法启动({err});中继继续,面板暂不可用");
            }
        }) {
        Ok(handle) => {
            println!(
                "lfd-stationd: 状态/命令 socket:{}",
                ipc::socket_path().display()
            );
            Some(handle)
        }
        Err(err) => {
            eprintln!("lfd-stationd: 状态 socket 线程无法启动({err});中继继续");
            None
        }
    }
}

fn format_dev_node(node: &str) -> String {
    if node.starts_with('/') {
        node.to_string()
    } else {
        format!("/dev/{node}")
    }
}

/// 生命周期事件的日志面(安静 = 无事件)。
fn report(event: LifecycleEvent) {
    match event {
        LifecycleEvent::Attached { node } => println!(
            "lfd-stationd: 找到 Apex 4 vendor 接口 {},虚拟 DualSense Edge 已创建(/dev/uhid)",
            format_dev_node(&node)
        ),
        LifecycleEvent::SessionEnded { error: Some(err) } => {
            eprintln!("lfd-stationd: 中继会话结束:{err}(已停震、虚拟设备已销毁,回到等待)")
        }
        LifecycleEvent::SessionEnded { error: None } => {
            println!("lfd-stationd: 中继会话结束(已停震、虚拟设备已销毁,回到等待)")
        }
        LifecycleEvent::OpenFailed { node, error } => {
            eprintln!(
                "lfd-stationd: 打开 {} 失败:{error}(继续等待)",
                format_dev_node(&node)
            )
        }
        LifecycleEvent::VirtualDeviceFailed { error } => {
            eprintln!(
                "lfd-stationd: 创建虚拟设备失败:{error}(检查 /dev/uhid 与 udev 规则;继续重试)"
            )
        }
    }
}

/// 按启动选项管理 SDL 隐身(工单 08):默认写 environment.d 的 ignore
/// hint,`--no-hide` 移除。失败只警告不退出——中继本体重于隐身配置,
/// 手柄不在/无权限都不该让服务崩(自启场景)。
fn apply_hide_option(options: &Options) {
    let dir = match install::default_config_home() {
        Ok(config_home) => config_home.join("environment.d"),
        Err(err) => {
            eprintln!("lfd-stationd: 无法确定配置目录(跳过隐身管理):{err}");
            return;
        }
    };
    let result = if options.hide {
        hide::ensure_hidden(&dir).map(|path| {
            format!(
                "lfd-stationd: SDL 隐身在位:{}(只对之后启动的进程生效,Steam 需重启)",
                path.display()
            )
        })
    } else {
        hide::ensure_visible(&dir).map(|()| {
            format!(
                "lfd-stationd: --no-hide:已移除 SDL 隐身({}),重启 Steam 后物理手柄对游戏可见",
                dir.join(hide::CONF_NAME).display()
            )
        })
    };
    match result {
        Ok(message) => println!("{message}"),
        Err(err) => eprintln!("lfd-stationd: 隐身配置失败(继续运行中继):{err}"),
    }
}

fn print_usage() {
    println!(
        "lfd-stationd {} —— Flydigi Apex 4 守护进程(虚拟 DualSense Edge 中继)

用法:lfd-stationd [--no-hide]

  --no-hide   不隐藏物理手柄:移除 environment.d 的 SDL ignore hint,
              重启 Steam 后物理手柄重新可见(调试物理手柄用)。
              默认隐藏:游戏只看到虚拟 DualSense Edge,无双重输入;
              systemd 用户服务见 `lfd-stationctl install`。",
        env!("CARGO_PKG_VERSION")
    );
}
