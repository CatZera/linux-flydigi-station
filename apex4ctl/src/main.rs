//! `apex4ctl` CLI 入口:薄接线,逻辑都在库里(面向假传输层测试)。
//!
//! 真实路径:先申请设备属主(与 apex4d 仲裁,见 docs/arbitration.md),
//! 再发现并打开 vendor 命令通道;手柄不在/无权限时给一句话退出,
//! 不堆栈、不重试。

use std::io;
use std::process::ExitCode;

use apex4ctl::info::run_info;
use apex4ctl::led::{led_usage, parse_led_args, run_led};
use apex4ctl::rumble::{RUMBLE_PULSE, run_rumble};
use apex4ctl::sleep::{run_sleep_get, run_sleep_set};
use apex4ctl::transport::HidrawTransport;
use apex4d::arbitration::DeviceClaim;
use apex4d::sysfs::SysfsHidrawSource;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("info") if args.len() == 1 => with_transport(|t| run_info(t)),
        Some("rumble") => cmd_rumble(&args[1..]),
        Some("sleep") => cmd_sleep(&args[1..]),
        Some("led") => cmd_led(&args[1..]),
        Some("help") | Some("--help") | Some("-h") => {
            print_usage();
            ExitCode::SUCCESS
        }
        Some(other) => {
            eprintln!("apex4ctl: 未知子命令或参数不对:{other}");
            print_usage();
            ExitCode::FAILURE
        }
        None => {
            print_usage();
            ExitCode::FAILURE
        }
    }
}

/// 申请属主 → 打开命令通道 → 跑子命令 → 打印结果。
///
/// 三段失败各是一句人话:被守护进程持有(WouldBlock)、手柄不在/无权限
/// (NotFound)、设备静默/应答坏(子命令的 IO 错误)。
fn with_transport(run: impl FnOnce(&mut HidrawTransport) -> io::Result<String>) -> ExitCode {
    // 属主仲裁先行:被守护进程持有时一句人话退出,不去争抢 hidraw
    let claim = match DeviceClaim::try_claim() {
        Ok(claim) => claim,
        Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
            eprintln!("apex4ctl: {e}");
            eprintln!("如需直连设备,请先停掉 apex4d(机制见 docs/arbitration.md)");
            return ExitCode::FAILURE;
        }
        Err(e) => {
            eprintln!("apex4ctl: 申请设备属主失败:{e}");
            return ExitCode::FAILURE;
        }
    };

    let mut transport = match HidrawTransport::open(&SysfsHidrawSource::new(), claim) {
        Ok(transport) => transport,
        Err(e) => {
            // 手柄不在 / udev 未授权:安静降级为一句话
            eprintln!("apex4ctl: {e}");
            return ExitCode::FAILURE;
        }
    };

    match run(&mut transport) {
        Ok(text) => {
            println!("{text}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("apex4ctl: {e}");
            ExitCode::FAILURE
        }
    }
}

fn cmd_rumble(args: &[String]) -> ExitCode {
    let intensities = match args {
        [left, right] => match (left.parse::<u8>(), right.parse::<u8>()) {
            (Ok(left), Ok(right)) => [left, right],
            _ => {
                eprintln!("apex4ctl: rumble 需要两个 0–255 的强度参数:<左> <右>,实际 {args:?}");
                return ExitCode::FAILURE;
            }
        },
        _ => {
            eprintln!("apex4ctl: rumble 需要两个 0–255 的强度参数:<左> <右>,实际 {args:?}");
            return ExitCode::FAILURE;
        }
    };
    let [left, right] = intensities;
    with_transport(|t| run_rumble(t, left, right, RUMBLE_PULSE))
}

fn cmd_sleep(args: &[String]) -> ExitCode {
    match args {
        [] => with_transport(|t| run_sleep_get(t)),
        [minutes] => match minutes.parse::<u8>() {
            Ok(minutes) => with_transport(|t| run_sleep_set(t, minutes)),
            Err(_) => {
                eprintln!("apex4ctl: 睡眠时间必须是 0–255 的整数(分钟),实际 {minutes:?}");
                ExitCode::FAILURE
            }
        },
        _ => {
            eprintln!("apex4ctl: sleep 至多一个参数:<分钟>(无参 = 查询),实际 {args:?}");
            ExitCode::FAILURE
        }
    }
}

fn cmd_led(args: &[String]) -> ExitCode {
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        print!("{}", led_usage());
        return ExitCode::SUCCESS;
    }
    let request = match parse_led_args(args) {
        Ok(request) => request,
        Err(message) => {
            eprintln!("apex4ctl led: {message}");
            eprintln!();
            eprint!("{}", led_usage());
            return ExitCode::FAILURE;
        }
    };
    with_transport(|t| run_led(t, &request))
}

fn print_usage() {
    println!(
        "apex4ctl {} —— Flydigi Apex 4 配置管理

用法:apex4ctl <子命令> [参数]

子命令(均标注安全级;危险操作执行前另有确认提示):
  info             设备信息:型号/MAC/固件/电量(0–5 级,6=充电)/CPU/连接类型/传感器 [安全]
  rumble <左> <右>  震动测试:左右马达各按 0–255 强度震一下,确认链路与马达健康 [安全]
  sleep [分钟]      查询/设置自动睡眠时间(分钟,0–255;省略参数 = 查询)[安全]
  led <预设>        灯效设置:on/breath/gradient/rainbow/off/default,立即生效、断电不保持(详见 led --help)[安全]
  config           配置档备份与恢复(后续工单)[写入需确认;保存到 flash 二次确认]",
        env!("CARGO_PKG_VERSION")
    );
}
