//! `apex4ctl` CLI 入口:薄接线,逻辑都在库里(面向假传输层测试)。
//!
//! 真实路径:先申请设备属主(与 apex4d 仲裁,见 docs/arbitration.md),
//! 再发现并打开 vendor 命令通道;手柄不在/无权限时给一句话退出,
//! 不堆栈、不重试。

use std::io::ErrorKind;
use std::process::ExitCode;

use apex4ctl::info::run_info;
use apex4ctl::led::{led_usage, parse_led_args, run_led};
use apex4ctl::transport::HidrawTransport;
use apex4d::arbitration::DeviceClaim;
use apex4d::sysfs::SysfsHidrawSource;

fn main() -> ExitCode {
    match std::env::args().nth(1).as_deref() {
        Some("info") => cmd_info(),
        Some("led") => cmd_led(),
        Some("help") | Some("--help") | Some("-h") => {
            print_usage();
            ExitCode::SUCCESS
        }
        Some(other) => {
            eprintln!("apex4ctl: 未知子命令:{other}");
            print_usage();
            ExitCode::FAILURE
        }
        None => {
            print_usage();
            ExitCode::FAILURE
        }
    }
}

fn cmd_info() -> ExitCode {
    // 属主仲裁先行:被守护进程持有时一句人话退出,不去争抢 hidraw
    let claim = match DeviceClaim::try_claim() {
        Ok(claim) => claim,
        Err(e) if e.kind() == ErrorKind::WouldBlock => {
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

    match run_info(&mut transport) {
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

fn cmd_led() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(2).collect();
    if argv.iter().any(|arg| arg == "--help" || arg == "-h") {
        print!("{}", led_usage());
        return ExitCode::SUCCESS;
    }
    let request = match parse_led_args(&argv) {
        Ok(request) => request,
        Err(message) => {
            eprintln!("apex4ctl led: {message}");
            eprintln!();
            eprint!("{}", led_usage());
            return ExitCode::FAILURE;
        }
    };

    // 属主仲裁先行:被守护进程持有时一句人话退出,不去争抢 hidraw
    let claim = match DeviceClaim::try_claim() {
        Ok(claim) => claim,
        Err(e) if e.kind() == ErrorKind::WouldBlock => {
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

    match run_led(&mut transport, &request) {
        Ok(text) => {
            println!("{text}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("apex4ctl led: {e}");
            ExitCode::FAILURE
        }
    }
}

fn print_usage() {
    println!(
        "apex4ctl {} —— Flydigi Apex 4 配置管理

用法:apex4ctl <子命令>

子命令:
  info    设备信息:型号/MAC/固件/电量(0–5 级,6=充电)/CPU/连接类型/传感器
  led     灯效设置:on/breath/gradient/rainbow/off/default(立即生效,断电不保持;详见 apex4ctl led --help)
  config  配置档备份与恢复(后续工单)",
        env!("CARGO_PKG_VERSION")
    );
}
