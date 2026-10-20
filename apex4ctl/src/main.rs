//! `apex4ctl` CLI 入口:薄接线,逻辑都在库里(面向假传输层测试)。
//!
//! 真实路径:先申请设备属主(与 apex4d 仲裁,见 docs/arbitration.md),
//! 再发现并打开 vendor 命令通道;手柄不在/无权限时给一句话退出,
//! 不堆栈、不重试。

use std::io::ErrorKind;
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use apex4ctl::config::run_config_dump;
use apex4ctl::info::run_info;
use apex4ctl::transport::HidrawTransport;
use apex4d::arbitration::DeviceClaim;
use apex4d::sysfs::SysfsHidrawSource;

fn main() -> ExitCode {
    match std::env::args().nth(1).as_deref() {
        Some("info") => cmd_info(),
        Some("config") => cmd_config(std::env::args().nth(2).as_deref()),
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

/// 申请设备属主并打开命令通道;手柄不在/被守护进程持有时给一句人话。
fn open_transport() -> Result<HidrawTransport, ExitCode> {
    // 属主仲裁先行:被守护进程持有时一句人话退出,不去争抢 hidraw
    let claim = match DeviceClaim::try_claim() {
        Ok(claim) => claim,
        Err(e) if e.kind() == ErrorKind::WouldBlock => {
            eprintln!("apex4ctl: {e}");
            eprintln!("如需直连设备,请先停掉 apex4d(机制见 docs/arbitration.md)");
            return Err(ExitCode::FAILURE);
        }
        Err(e) => {
            eprintln!("apex4ctl: 申请设备属主失败:{e}");
            return Err(ExitCode::FAILURE);
        }
    };

    HidrawTransport::open(&SysfsHidrawSource::new(), claim).map_err(|e| {
        // 手柄不在 / udev 未授权:安静降级为一句话
        eprintln!("apex4ctl: {e}");
        ExitCode::FAILURE
    })
}

fn cmd_info() -> ExitCode {
    let mut transport = match open_transport() {
        Ok(transport) => transport,
        Err(code) => return code,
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

/// `apex4ctl config <子命令>`:MVP 只做 dump(纯读、无风险)。
fn cmd_config(sub: Option<&str>) -> ExitCode {
    match sub {
        Some("dump") => cmd_config_dump(
            std::env::args().nth(3).as_deref(),
            std::env::args().nth(4).as_deref(),
        ),
        Some(other) => {
            eprintln!("apex4ctl: 未知 config 子命令:{other}");
            print_config_usage();
            ExitCode::FAILURE
        }
        None => {
            print_config_usage();
            ExitCode::FAILURE
        }
    }
}

/// `apex4ctl config dump [槽位] [文件]`:导出 790B config blob +
/// 500B LED blob + 元数据到备份文件。槽位 0–3 = 手柄配置档,
/// 4–7 = NS 模式 profile,默认 0。
fn cmd_config_dump(slot_arg: Option<&str>, file_arg: Option<&str>) -> ExitCode {
    let slot: u8 = match slot_arg.unwrap_or("0").parse() {
        Ok(slot) if slot <= 7 => slot,
        _ => {
            eprintln!("apex4ctl: 槽位必须是 0..=7(0–3 = 手柄配置档,4–7 = NS 模式 profile)");
            return ExitCode::FAILURE;
        }
    };

    let mut transport = match open_transport() {
        Ok(transport) => transport,
        Err(code) => return code,
    };

    let dumped_at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    match run_config_dump(&mut transport, slot, dumped_at) {
        Ok(dump) => {
            let path = match file_arg {
                Some(path) => std::path::PathBuf::from(path),
                None => std::path::PathBuf::from(&dump.file_name),
            };
            if let Err(e) = std::fs::write(&path, &dump.file_bytes) {
                eprintln!("apex4ctl: 写入 {} 失败:{e}", path.display());
                return ExitCode::FAILURE;
            }
            println!(
                "已导出槽位 {slot} 的配置档 → {}\n  config blob: {} 字节\n  LED blob: {} 字节\n  dump 时间: unix {dumped_at}",
                path.display(),
                dump.config_len,
                dump.led_len,
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("apex4ctl: {e}");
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
  led     灯效设置(后续工单)
  config  配置档备份与恢复:
            apex4ctl config dump [槽位] [文件]
              导出配置档(纯读,无风险);槽位 0–3 = 手柄配置档、4–7 = NS 模式,
              默认 0;文件省略时用 apex4-config-槽位-时间戳.ap4dump",
        env!("CARGO_PKG_VERSION")
    );
}

fn print_config_usage() {
    println!(
        "用法:apex4ctl config dump [槽位] [文件]

dump:导出当前配置档(790B config blob + 500B LED blob + 元数据)为
备份文件,供 restore(工单 12)与 .fdgprofile 互导(工单 13)使用。
纯读操作,不改动手柄任何状态。"
    );
}
