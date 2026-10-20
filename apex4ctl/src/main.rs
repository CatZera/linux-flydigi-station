//! `apex4ctl` CLI 入口:薄接线,逻辑都在库里(面向假传输层测试)。
//!
//! 真实路径:先申请设备属主(与 apex4d 仲裁,见 docs/arbitration.md),
//! 再发现并打开 vendor 命令通道;手柄不在/无权限时给一句话退出,
//! 不堆栈、不重试。

use std::io;
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use apex4ctl::config::run_config_dump;
use apex4ctl::info::run_info;
use apex4ctl::install::{resolve_exec, run_install};
use apex4ctl::led::{led_usage, parse_led_args, run_led};
use apex4ctl::rumble::{RUMBLE_PULSE, run_rumble};
use apex4ctl::sleep::{run_sleep_get, run_sleep_set};
use apex4ctl::transport::HidrawTransport;
use apex4d::arbitration::DeviceClaim;
use apex4d::install as pkg;
use apex4d::sysfs::SysfsHidrawSource;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("info") if args.len() == 1 => with_transport(|t| run_info(t)),
        Some("rumble") => cmd_rumble(&args[1..]),
        Some("sleep") => cmd_sleep(&args[1..]),
        Some("led") => cmd_led(&args[1..]),
        Some("config") => cmd_config(&args[1..]),
        Some("install") => cmd_install(&args[1..]),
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

/// `apex4ctl install [--exec <路径>]`:一次安装、永久生效(工单 08)。
///
/// 用户侧文件(服务单元、environment.d 隐身、udev 规则副本)直接落位;
/// root 步骤打印 fish 指引由用户执行。安装后尝试 `systemctl --user
/// daemon-reload` + `enable --now`(失败只提示手写命令,不回滚)。
fn cmd_install(args: &[String]) -> ExitCode {
    let exec_arg = match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<&str>>()
        .as_slice()
    {
        [] => None,
        ["--exec", path] => Some((*path).to_string()),
        ["-h" | "--help"] => {
            println!(
                "用法:apex4ctl install [--exec <apex4d 路径>]

安装 udev 规则副本、systemd 用户服务与 SDL 隐身配置(一次装好永久
生效)。守护进程位置按顺序解析:--exec 显式指定 > apex4ctl 旁边 >
PATH。需要 root 的两步(udev 规则、uhid 模块加载)会打印 fish 语法
的命令,由你执行。"
            );
            return ExitCode::SUCCESS;
        }
        other => {
            eprintln!("apex4ctl install: 参数不对:{other:?}(可用:--exec <路径>)");
            return ExitCode::FAILURE;
        }
    };

    let exec = match resolve_exec(exec_arg.as_deref()) {
        Ok(exec) => exec,
        Err(err) => {
            eprintln!("apex4ctl install: {err}");
            return ExitCode::FAILURE;
        }
    };
    let (config_home, data_home) = match (pkg::default_config_home(), pkg::default_data_home()) {
        (Ok(config_home), Ok(data_home)) => (config_home, data_home),
        (config, data) => {
            if let Err(err) = config {
                eprintln!("apex4ctl install: {err}");
            }
            if let Err(err) = data {
                eprintln!("apex4ctl install: {err}");
            }
            return ExitCode::FAILURE;
        }
    };

    let summary = match run_install(&config_home, &data_home, &exec.display().to_string()) {
        Ok(summary) => summary,
        Err(err) => {
            eprintln!("apex4ctl install: 写入用户文件失败:{err}");
            return ExitCode::FAILURE;
        }
    };
    println!("{summary}");

    // 薄接线:重载用户 systemd 并启用服务(插上即工作);失败不回滚,
    // 手写命令在指引里。
    if !try_systemctl(&["--user", "daemon-reload"]) {
        eprintln!("apex4ctl install: systemctl --user daemon-reload 失败(服务下次登录才生效)");
    }
    if !try_systemctl(&["--user", "enable", "--now", "apex4d"]) {
        eprintln!("apex4ctl install: 启用服务失败,请手动执行(fish):");
        eprintln!("  systemctl --user enable --now apex4d");
    }
    ExitCode::SUCCESS
}

/// 跑一条 systemctl,成功与否都返回(安装不因 systemd 缺席而失败)。
fn try_systemctl(args: &[&str]) -> bool {
    std::process::Command::new("systemctl")
        .args(args)
        .output()
        .is_ok_and(|out| out.status.success())
}

/// `apex4ctl config <子命令>`:MVP 只做 dump(纯读、无风险)。
fn cmd_config(args: &[String]) -> ExitCode {
    match args.first().map(String::as_str) {
        Some("dump") => cmd_config_dump(&args[1..]),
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
fn cmd_config_dump(args: &[String]) -> ExitCode {
    if args.len() > 2 {
        eprintln!("apex4ctl: config dump 至多两个参数:[槽位] [文件],实际 {args:?}");
        return ExitCode::FAILURE;
    }
    let slot: u8 = match args.first().map(String::as_str).unwrap_or("0").parse() {
        Ok(slot) if slot <= 7 => slot,
        _ => {
            eprintln!("apex4ctl: 槽位必须是 0..=7(0–3 = 手柄配置档,4–7 = NS 模式 profile)");
            return ExitCode::FAILURE;
        }
    };
    let file_arg = args.get(1).map(String::as_str);

    let dumped_at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    with_transport(move |t| {
        let dump = run_config_dump(t, slot, dumped_at)?;
        let path = match file_arg {
            Some(path) => std::path::PathBuf::from(path),
            None => std::path::PathBuf::from(&dump.file_name),
        };
        std::fs::write(&path, &dump.file_bytes)
            .map_err(|e| io::Error::other(format!("写入 {} 失败:{e}", path.display())))?;
        Ok(format!(
            "已导出槽位 {slot} 的配置档 → {}\n  config blob: {} 字节\n  LED blob: {} 字节\n  dump 时间: unix {dumped_at}",
            path.display(),
            dump.config_len,
            dump.led_len,
        ))
    })
}

fn print_usage() {
    println!(
        "apex4ctl {} —— Flydigi Apex 4 配置管理

用法:apex4ctl <子命令> [参数]

子命令(均标注安全级;危险操作执行前另有确认提示):
  install [--exec <路径>]
                   一次安装永久生效:udev 规则 + systemd 用户服务 + SDL 隐身;
                   root 步骤打印 fish 命令由你执行(详见 install --help)[安全]
  info             设备信息:型号/MAC/固件/电量(0–5 级,6=充电)/CPU/连接类型/传感器 [安全]
  rumble <左> <右>  震动测试:左右马达各按 0–255 强度震一下,确认链路与马达健康 [安全]
  sleep [分钟]      查询/设置自动睡眠时间(分钟,0–255;省略参数 = 查询)[安全]
  led <预设>        灯效设置:on/breath/gradient/rainbow/off/default,立即生效、断电不保持(详见 led --help)[安全]
  config dump [槽位] [文件]
                   导出配置档备份:790B config blob + 500B LED blob + 元数据(格式见 docs/dump-format.md);
                   槽位 0–3 = 手柄配置档、4–7 = NS 模式,默认 0;文件省略时用
                   apex4-config-槽位-时间戳.ap4dump;restore(工单 12)与 .fdgprofile
                   互导(工单 13)以该文件为地基 [纯读,无风险]",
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
