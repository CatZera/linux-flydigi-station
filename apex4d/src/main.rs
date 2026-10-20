//! `apex4d` 守护进程入口:设备属主仲裁 + 生命周期监督者 + 信号收尾。
//!
//! 节拍在这里,状态机在 [`apex4d::lifecycle`]:空闲时每 2 s 轮询插拔
//! (手柄不在安静等待),会话中每 500 µs 一拍(vendor 读、uhid 事件、
//! feature 应答同拍完成)。拔线/开关机/睡眠唤醒由会话读错误驱动自动
//! 恢复;SIGTERM/SIGINT 经信号旗标走同一条拆台路径——先向手柄写
//! `05 0F 00 00` 停震,再销毁虚拟设备(顺序与幂等由接缝测试钉死)。

use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use apex4d::arbitration::DeviceClaim;
use apex4d::lifecycle::{LifecycleEvent, Supervisor};
use apex4d::sysfs::SysfsHidrawSource;
use apex4d::uhid_dev::DevUhidBackend;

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

fn main() {
    // 设备属主仲裁(docs/arbitration.md):拿不到就让人话退出,
    // 不与 CLI/另一实例争抢命令通道
    let _claim = match DeviceClaim::try_claim() {
        Ok(claim) => claim,
        Err(err) => {
            eprintln!("apex4d: 无法获得设备属主({err});另一个 apex4d/apex4ctl 正持有命令通道");
            std::process::exit(1);
        }
    };
    install_shutdown_signals();

    let source = SysfsHidrawSource::new();
    let backend = DevUhidBackend::new();
    let mut supervisor = Supervisor::new(&source, &backend);

    println!(
        "apex4d {}:等待 Flydigi Apex 4(DInput vendor 接口,描述符前缀 06 a0 ff)",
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
    println!("apex4d: 已退出(震动已清零、虚拟设备已销毁)");
}

/// 生命周期事件的日志面(安静 = 无事件)。
fn report(event: LifecycleEvent) {
    match event {
        LifecycleEvent::Attached { node } => println!(
            "apex4d: 找到 Apex 4 vendor 接口 /{node},虚拟 DualSense Edge 已创建(/dev/uhid)"
        ),
        LifecycleEvent::SessionEnded { error: Some(err) } => {
            eprintln!("apex4d: 中继会话结束:{err}(已停震、虚拟设备已销毁,回到等待)")
        }
        LifecycleEvent::SessionEnded { error: None } => {
            println!("apex4d: 中继会话结束(已停震、虚拟设备已销毁,回到等待)")
        }
        LifecycleEvent::OpenFailed { node, error } => {
            eprintln!("apex4d: 打开 /{node} 失败:{error}(继续等待)")
        }
        LifecycleEvent::VirtualDeviceFailed { error } => {
            eprintln!("apex4d: 创建虚拟设备失败:{error}(检查 /dev/uhid 与 udev 规则;继续重试)")
        }
    }
}
