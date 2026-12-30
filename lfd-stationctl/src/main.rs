//! `lfd-stationctl` CLI 入口:薄接线,逻辑都在库里(面向假传输层测试)。
//!
//! 真实路径:先申请设备属主(与 lfd-stationd 仲裁,见 docs/arbitration.md),
//! 再发现并打开 vendor 命令通道;手柄不在/无权限时给一句话退出,
//! 不堆栈、不重试。

use std::io;
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use lfd_stationctl::config::run_config_dump;
use lfd_stationctl::config::{
    SaveArgs, config_usage, load_restore_file, parse_restore_args, parse_save_args,
    parse_slot_positional, run_config_restore, run_config_save,
};
use lfd_stationctl::fdgprofile::{ProfileLayout, export_fdg_from_dump, import_fdg_profile};
use lfd_stationctl::info::run_info;
use lfd_stationctl::install::{resolve_exec, run_install};
use lfd_stationctl::keymap::keymap_usage;
use lfd_stationctl::led::{led_usage, parse_led_args, run_led};
use lfd_stationctl::macros::macro_usage;
use lfd_stationctl::rumble::{RUMBLE_PULSE, run_rumble};
use lfd_stationctl::sleep::{run_sleep_get, run_sleep_set};
use lfd_stationctl::status::run_status;
use lfd_stationctl::transport::HidrawTransport;
use lfd_station_device::arbitration::DeviceClaim;
use lfd_station_device::install as pkg;
use lfd_station_device::sysfs::SysfsHidrawSource;
use lfd_station_device::usbfs::SysfsUsbFs;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("info") if args.len() == 1 => with_transport(|t| run_info(t)),
        Some("status") if args.len() == 1 => cmd_status(),
        Some("rumble") => cmd_rumble(&args[1..]),
        Some("sleep") => cmd_sleep(&args[1..]),
        Some("led") => cmd_led(&args[1..]),
        Some("keymap") => cmd_keymap(&args[1..]),
        Some("macro") => cmd_macro(&args[1..]),
        Some("mode") => cmd_mode(&args[1..]),
        Some("forceadapt") => cmd_forceadapt(&args[1..]),
        Some("config") => cmd_config(&args[1..]),
        Some("install") => cmd_install(&args[1..]),
        Some("help") | Some("--help") | Some("-h") => {
            print_usage();
            ExitCode::SUCCESS
        }
        Some(other) => {
            eprintln!("lfd-stationctl: 未知子命令或参数不对:{other}");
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
            eprintln!("lfd-stationctl: {e}");
            eprintln!("如需直连设备,请先停掉 lfd-stationd(机制见 docs/arbitration.md)");
            return ExitCode::FAILURE;
        }
        Err(e) => {
            eprintln!("lfd-stationctl: 申请设备属主失败:{e}");
            return ExitCode::FAILURE;
        }
    };

    let mut transport = match HidrawTransport::open(&SysfsHidrawSource::new(), claim) {
        Ok(transport) => transport,
        Err(e) => {
            // 手柄不在 / udev 未授权:安静降级为一句话
            eprintln!("lfd-stationctl: {e}");
            return ExitCode::FAILURE;
        }
    };

    match run(&mut transport) {
        Ok(text) => {
            println!("{text}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("lfd-stationctl: {e}");
            ExitCode::FAILURE
        }
    }
}

/// `lfd-stationctl status`:读 daemon socket 的一行终端版(不直连设备,
/// 守护进程在跑就能查——与 Web 面板同一条链路)。
fn cmd_status() -> ExitCode {
    match run_status() {
        Ok(line) => {
            println!("{line}");
            ExitCode::SUCCESS
        }
        Err(message) => {
            eprintln!("lfd-stationctl: {message}");
            ExitCode::FAILURE
        }
    }
}

fn cmd_rumble(args: &[String]) -> ExitCode {
    let intensities = match args {
        [left, right] => match (left.parse::<u8>(), right.parse::<u8>()) {
            (Ok(left), Ok(right)) => [left, right],
            _ => {
                eprintln!(
                    "lfd-stationctl: rumble 需要两个 0–255 的强度参数:<左> <右>,实际 {args:?}"
                );
                return ExitCode::FAILURE;
            }
        },
        _ => {
            eprintln!("lfd-stationctl: rumble 需要两个 0–255 的强度参数:<左> <右>,实际 {args:?}");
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
                eprintln!("lfd-stationctl: 睡眠时间必须是 0–255 的整数(分钟),实际 {minutes:?}");
                ExitCode::FAILURE
            }
        },
        _ => {
            eprintln!("lfd-stationctl: sleep 至多一个参数:<分钟>(无参 = 查询),实际 {args:?}");
            ExitCode::FAILURE
        }
    }
}

/// `lfd-stationctl mode [xinput|dinput [--wait 秒]]`(M4-mode 工单 01):
/// USB 模式双向切换。无参 = 只读 sysfs 显示当前模式;xinput 走
/// with_transport(属主仲裁 → DInput 通道 05 ED);dinput 走 usbfs
/// (A5 17,前置分支在碰 usbfs 之前判定)。逻辑在库里面向假件测试。
fn cmd_mode(args: &[String]) -> ExitCode {
    use lfd_stationctl::mode::{
        ModeWait, mode_usage, parse_mode_dinput_args, run_mode_dinput, run_mode_show,
        run_mode_xinput, xinput_precheck,
    };
    match args.first().map(String::as_str) {
        None => {
            println!("{}", run_mode_show(&SysfsUsbFs::new()));
            ExitCode::SUCCESS
        }
        Some("xinput") if args.len() == 1 => {
            // 前置探测在申请属主之前:已是 XInput/不在位时不争锁、不发帧
            match xinput_precheck(&SysfsUsbFs::new()) {
                Ok(Some(note)) => {
                    println!("{note}");
                    ExitCode::SUCCESS
                }
                Ok(None) => with_transport(|t| run_mode_xinput(t)),
                Err(message) => {
                    eprintln!("lfd-stationctl mode xinput: {message}");
                    ExitCode::FAILURE
                }
            }
        }
        Some("dinput") => {
            let wait_seconds = match parse_mode_dinput_args(&args[1..]) {
                Ok(wait) => wait,
                Err(message) => {
                    eprintln!("lfd-stationctl mode dinput: {message}\n\n{}", mode_usage());
                    return ExitCode::FAILURE;
                }
            };
            let wait = wait_seconds.map(ModeWait::from_seconds);
            match run_mode_dinput(&SysfsUsbFs::new(), wait) {
                Ok(text) => {
                    println!("{text}");
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("lfd-stationctl mode dinput: {e}");
                    ExitCode::FAILURE
                }
            }
        }
        Some("help") | Some("--help") | Some("-h") => {
            println!("{}", mode_usage());
            ExitCode::SUCCESS
        }
        other => {
            eprintln!(
                "lfd-stationctl mode: 需要 xinput、dinput 或无参(显示当前模式),实际 {other:?}\n\n{}",
                mode_usage()
            );
            ExitCode::FAILURE
        }
    }
}

fn cmd_forceadapt(args: &[String]) -> ExitCode {
    use lfd_stationctl::forceadapt::{
        forceadapt_usage, parse_forceadapt_args, parse_show_args, run_forceadapt,
        run_forceadapt_show,
    };
    match args.first().map(String::as_str) {
        Some("show") => match parse_show_args(&args[1..]) {
            Ok(slot) => with_transport(|t| run_forceadapt_show(t, slot)),
            Err(e) => {
                eprintln!("lfd-stationctl forceadapt: {e}\n\n{}", forceadapt_usage());
                ExitCode::FAILURE
            }
        },
        Some("set") => match parse_forceadapt_args(args) {
            Ok(req) => with_transport(|t| run_forceadapt(t, &req)),
            Err(e) => {
                eprintln!("lfd-stationctl forceadapt: {e}\n\n{}", forceadapt_usage());
                ExitCode::FAILURE
            }
        },
        Some("help") | Some("--help") | Some("-h") => {
            println!("{}", forceadapt_usage());
            ExitCode::SUCCESS
        }
        other => {
            eprintln!(
                "lfd-stationctl forceadapt: 需要 show 或 set,实际 {other:?}\n\n{}",
                forceadapt_usage()
            );
            ExitCode::FAILURE
        }
    }
}

/// `lfd-stationctl keymap show|set`(M4-1 工单 03):键表查看/单键设置,
/// 均为薄接线,逻辑在库里;set 的 diff/`--yes` 门禁同 restore 纪律。
fn cmd_keymap(args: &[String]) -> ExitCode {
    use lfd_stationctl::config::parse_slot_only_args;
    use lfd_stationctl::keymap::{parse_keymap_set_args, run_keymap_set, run_keymap_show};
    match args.first().map(String::as_str) {
        Some("show") => match parse_slot_only_args(&args[1..]) {
            Ok(slot) => with_transport(|t| run_keymap_show(t, slot)),
            Err(e) => {
                eprintln!("lfd-stationctl keymap: {e}\n\n{}", keymap_usage());
                ExitCode::FAILURE
            }
        },
        Some("set") => match parse_keymap_set_args(args) {
            Ok(req) => with_transport(|t| run_keymap_set(t, &req)),
            Err(e) => {
                eprintln!("lfd-stationctl keymap: {e}\n\n{}", keymap_usage());
                ExitCode::FAILURE
            }
        },
        Some("help") | Some("--help") | Some("-h") => {
            println!("{}", keymap_usage());
            ExitCode::SUCCESS
        }
        other => {
            eprintln!(
                "lfd-stationctl keymap: 需要 show 或 set,实际 {other:?}\n\n{}",
                keymap_usage()
            );
            ExitCode::FAILURE
        }
    }
}

/// `lfd-stationctl macro show|write`(M4-1 工单 03):宏查看/JSON 写入。
/// 文件读盘与严格解析在打开设备之前(load_macro_file),坏文件一句人话
/// 退出;写路径的 diff/`--yes` 门禁同 restore 纪律。
fn cmd_macro(args: &[String]) -> ExitCode {
    use lfd_stationctl::config::parse_slot_only_args;
    use lfd_stationctl::macros::{
        load_macro_file, parse_macro_write_args, run_macro_show, run_macro_write,
    };
    match args.first().map(String::as_str) {
        Some("show") => match parse_slot_only_args(&args[1..]) {
            Ok(slot) => with_transport(|t| run_macro_show(t, slot)),
            Err(e) => {
                eprintln!("lfd-stationctl macro: {e}\n\n{}", macro_usage());
                ExitCode::FAILURE
            }
        },
        Some("write") => {
            let parsed = match parse_macro_write_args(args) {
                Ok(parsed) => parsed,
                Err(e) => {
                    eprintln!("lfd-stationctl macro: {e}\n\n{}", macro_usage());
                    return ExitCode::FAILURE;
                }
            };
            // 文件装载(读盘 + 严格 JSON 解析)在申请设备属主之前完成:
            // 坏文件不打开设备、不发任何帧
            let request = match load_macro_file(&parsed) {
                Ok(request) => request,
                Err(e) => {
                    eprintln!("lfd-stationctl macro: {e}");
                    return ExitCode::FAILURE;
                }
            };
            with_transport(move |t| run_macro_write(t, &request))
        }
        Some("help") | Some("--help") | Some("-h") => {
            println!("{}", macro_usage());
            ExitCode::SUCCESS
        }
        other => {
            eprintln!(
                "lfd-stationctl macro: 需要 show 或 write,实际 {other:?}\n\n{}",
                macro_usage()
            );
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
            eprintln!("lfd-stationctl led: {message}");
            eprintln!();
            eprint!("{}", led_usage());
            return ExitCode::FAILURE;
        }
    };
    with_transport(|t| run_led(t, &request))
}

/// `lfd-stationctl install [--exec <路径>]`:一次安装、永久生效(工单 08)。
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
                "用法:lfd-stationctl install [--exec <lfd-stationd 路径>]

安装 udev 规则副本、systemd 用户服务与 SDL 隐身配置(一次装好永久
生效)。守护进程位置按顺序解析:--exec 显式指定 > lfd-stationctl 旁边 >
PATH。需要 root 的两步(udev 规则、uhid 模块加载)会打印 fish 语法
的命令,由你执行。"
            );
            return ExitCode::SUCCESS;
        }
        other => {
            eprintln!("lfd-stationctl install: 参数不对:{other:?}(可用:--exec <路径>)");
            return ExitCode::FAILURE;
        }
    };

    let exec = match resolve_exec(exec_arg.as_deref()) {
        Ok(exec) => exec,
        Err(err) => {
            eprintln!("lfd-stationctl install: {err}");
            return ExitCode::FAILURE;
        }
    };
    let (config_home, data_home) = match (pkg::default_config_home(), pkg::default_data_home()) {
        (Ok(config_home), Ok(data_home)) => (config_home, data_home),
        (config, data) => {
            if let Err(err) = config {
                eprintln!("lfd-stationctl install: {err}");
            }
            if let Err(err) = data {
                eprintln!("lfd-stationctl install: {err}");
            }
            return ExitCode::FAILURE;
        }
    };

    let summary = match run_install(&config_home, &data_home, &exec.display().to_string()) {
        Ok(summary) => summary,
        Err(err) => {
            eprintln!("lfd-stationctl install: 写入用户文件失败:{err}");
            return ExitCode::FAILURE;
        }
    };
    println!("{summary}");

    // 薄接线:重载用户 systemd 并启用服务(插上即工作);失败不回滚,
    // 手写命令在指引里。
    if !try_systemctl(&["--user", "daemon-reload"]) {
        eprintln!(
            "lfd-stationctl install: systemctl --user daemon-reload 失败(服务下次登录才生效)"
        );
    }
    if !try_systemctl(&["--user", "enable", "--now", "lfd-stationd"]) {
        eprintln!("lfd-stationctl install: 启用服务失败,请手动执行(fish):");
        eprintln!("  systemctl --user enable --now lfd-stationd");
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

/// `lfd-stationctl config <子命令>`:dump(纯读)/ restore(需确认)/
/// save(flash 保存,二次确认)、import-fdg / export-fdg(纯文件
/// 转换,不连设备)。
fn cmd_config(args: &[String]) -> ExitCode {
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        print_config_usage();
        return ExitCode::SUCCESS;
    }
    match args.first().map(String::as_str) {
        Some("dump") => cmd_config_dump(&args[1..]),
        Some("restore") => cmd_config_restore(&args[1..]),
        Some("save") => cmd_config_save(&args[1..]),
        Some("title") => cmd_config_title(&args[1..]),
        Some("use") => cmd_config_use(&args[1..]),
        Some("list") => cmd_config_list(&args[1..]),
        Some("import-fdg") => cmd_config_import_fdg(&args[1..]),
        Some("export-fdg") => cmd_config_export_fdg(&args[1..]),
        Some(other) => {
            eprintln!("lfd-stationctl: 未知 config 子命令:{other}");
            print_config_usage();
            ExitCode::FAILURE
        }
        None => {
            print_config_usage();
            ExitCode::FAILURE
        }
    }
}

/// `lfd-stationctl config restore [--factory] <文件> [--slot 0-7] [--yes]`:
/// 读当前配置 → diff 展示 → `--yes` 才写入。`--factory` = 出厂基线回写
/// (k2 无设备端恢复出厂命令,基线自备)。
fn cmd_config_restore(args: &[String]) -> ExitCode {
    let parsed = match parse_restore_args(args) {
        Ok(parsed) => parsed,
        Err(message) => {
            eprintln!("lfd-stationctl config restore: {message}");
            return ExitCode::FAILURE;
        }
    };
    let request = match load_restore_file(&parsed) {
        Ok(request) => request,
        Err(message) => {
            eprintln!("lfd-stationctl config restore: {message}");
            return ExitCode::FAILURE;
        }
    };
    with_transport(move |t| run_config_restore(t, &request))
}

/// `lfd-stationctl config save [--slot 0-7] [--yes]`:保存到 flash(05 50 03)。
/// `--yes` 是二次确认(第二道,第一道是写入时的 --yes);不保存则断电丢失。
fn cmd_config_save(args: &[String]) -> ExitCode {
    let SaveArgs { slot, yes } = match parse_save_args(args) {
        Ok(parsed) => parsed,
        Err(message) => {
            eprintln!("lfd-stationctl config save: {message}");
            return ExitCode::FAILURE;
        }
    };
    with_transport(move |t| run_config_save(t, slot, yes))
}

/// `lfd-stationctl config title get|set`(M4-5 工单 02):配置档标题的
/// 查看/改名;get 复用 show 型槽位解析,set 的 diff/`--yes` 门禁与
/// 断电文案同 restore 纪律(标题超长在打开设备之前拒绝)。
fn cmd_config_title(args: &[String]) -> ExitCode {
    use lfd_stationctl::config::parse_slot_only_args;
    use lfd_stationctl::profile::{parse_title_set_args, run_title_get, run_title_set};
    match args.first().map(String::as_str) {
        Some("get") => match parse_slot_only_args(&args[1..]) {
            Ok(slot) => with_transport(|t| run_title_get(t, slot)),
            Err(e) => {
                eprintln!("lfd-stationctl config title: {e}");
                ExitCode::FAILURE
            }
        },
        Some("set") => match parse_title_set_args(args) {
            Ok(req) => with_transport(move |t| run_title_set(t, &req)),
            Err(e) => {
                eprintln!("lfd-stationctl config title: {e}");
                ExitCode::FAILURE
            }
        },
        Some("help") | Some("--help") | Some("-h") => {
            print_config_usage();
            ExitCode::SUCCESS
        }
        other => {
            eprintln!(
                "lfd-stationctl config title: 需要 get 或 set,实际 {other:?}\n(完整用法见 lfd-stationctl config --help)"
            );
            ExitCode::FAILURE
        }
    }
}

/// `lfd-stationctl config use <槽>`:切换激活配置档(05 50 05),灯效/
/// 映射立即跟随;槽号在打开设备之前校验(0–3 手柄档,4–7 NS 档)。
fn cmd_config_use(args: &[String]) -> ExitCode {
    use lfd_stationctl::profile::{parse_use_args, run_use};
    match parse_use_args(args) {
        Ok(slot) => with_transport(move |t| run_use(t, slot)),
        Err(e) => {
            eprintln!("lfd-stationctl config use: {e}");
            ExitCode::FAILURE
        }
    }
}

/// `lfd-stationctl config list`:8 槽标题 + 激活标记(读序纪律见
/// profile 模块文档);不收参数。
fn cmd_config_list(args: &[String]) -> ExitCode {
    use lfd_stationctl::profile::run_list;
    if !args.is_empty() {
        eprintln!("lfd-stationctl config list 不收参数(实际 {args:?};用法见 config --help)");
        return ExitCode::FAILURE;
    }
    with_transport(|t| run_list(t))
}

/// 当前 unix 秒(时钟早于纪元时取 0):dump 与 import-fdg 的
/// `dumped_at` 同一份计算,文件名与文件头内的时刻一致。
fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// `lfd-stationctl config dump [槽位] [文件]`:导出 790B config blob +
/// 500B LED blob + 元数据到备份文件。槽位 0–3 = 手柄配置档,
/// 4–7 = NS 模式 profile,默认 0。
fn cmd_config_dump(args: &[String]) -> ExitCode {
    if args.len() > 2 {
        eprintln!("lfd-stationctl: config dump 至多两个参数:[槽位] [文件],实际 {args:?}");
        return ExitCode::FAILURE;
    }
    let slot: u8 = match parse_slot_positional(args.first().map(String::as_str)) {
        Ok(slot) => slot,
        Err(message) => {
            eprintln!("lfd-stationctl: {message}");
            return ExitCode::FAILURE;
        }
    };
    let file_arg = args.get(1).map(String::as_str);

    let dumped_at = unix_now();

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

/// 默认输出路径:与输入同目录、同主干、换扩展名(不覆盖输入本身)。
fn sibling_with_extension(input: &std::path::Path, ext: &str) -> std::path::PathBuf {
    let mut out = input.to_path_buf();
    out.set_extension(ext);
    out
}

/// `lfd-stationctl config import-fdg <.fdgprofile> [槽位] [输出]`:把 mac/
/// Windows 社区分享的 `.fdgprofile`(原始 config blob)包成可 restore
/// 的 `.ap4dump`。纯文件转换,不需要手柄在位。
fn cmd_config_import_fdg(args: &[String]) -> ExitCode {
    if args.is_empty() || args.len() > 3 {
        eprintln!(
            "lfd-stationctl: 用法:config import-fdg <.fdgprofile 文件> [槽位] [输出文件],实际 {args:?}"
        );
        return ExitCode::FAILURE;
    }
    let input = std::path::PathBuf::from(&args[0]);
    let slot: u8 = match parse_slot_positional(args.get(1).map(|s| s.as_str())) {
        Ok(slot) => slot,
        Err(message) => {
            eprintln!("lfd-stationctl: {message}");
            return ExitCode::FAILURE;
        }
    };
    let output = args
        .get(2)
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| sibling_with_extension(&input, "ap4dump"));

    let fdg = match std::fs::read(&input) {
        Ok(bytes) => bytes,
        Err(e) => {
            eprintln!("lfd-stationctl: 读取 {} 失败:{e}", input.display());
            return ExitCode::FAILURE;
        }
    };
    let dumped_at = unix_now();
    let imported = match import_fdg_profile(&fdg, slot, dumped_at) {
        Ok(imported) => imported,
        Err(e) => {
            eprintln!(
                "lfd-stationctl: {} 不是可导入的 .fdgprofile:{e}",
                input.display()
            );
            return ExitCode::FAILURE;
        }
    };
    if let Err(e) = std::fs::write(&output, &imported.file_bytes) {
        eprintln!("lfd-stationctl: 写入 {} 失败:{e}", output.display());
        return ExitCode::FAILURE;
    }

    let mut summary = format!(
        "已导入 {} → {}\n  config blob: {} 字节,槽位 {slot}\n  可用 config restore(工单 12)写回设备",
        input.display(),
        output.display(),
        imported.config_len,
    );
    if imported.layout == ProfileLayout::V31 {
        summary.push_str(
            "\n  注意:v3.1 布局(840 字节)未在本固件出现(仅 SDK 存在),已按头内长度导入,restore 效果未验证",
        );
    }
    summary.push_str(
        "\n  注意:.fdgprofile 不含灯效数据,备份档 LED 段为出厂默认渐变——restore 后该槽灯效会回到出厂状态",
    );
    println!("{summary}");
    ExitCode::SUCCESS
}

/// `lfd-stationctl config export-fdg <.ap4dump> [输出]`:从备份档取出 config
/// blob,存成社区通用的 `.fdgprofile`(原始 blob 本身)。纯文件转换,
/// 不需要手柄在位。
fn cmd_config_export_fdg(args: &[String]) -> ExitCode {
    if args.is_empty() || args.len() > 2 {
        eprintln!(
            "lfd-stationctl: 用法:config export-fdg <.ap4dump 文件> [输出文件],实际 {args:?}"
        );
        return ExitCode::FAILURE;
    }
    let input = std::path::PathBuf::from(&args[0]);
    let output = args
        .get(1)
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| sibling_with_extension(&input, "fdgprofile"));

    let dump = match std::fs::read(&input) {
        Ok(bytes) => bytes,
        Err(e) => {
            eprintln!("lfd-stationctl: 读取 {} 失败:{e}", input.display());
            return ExitCode::FAILURE;
        }
    };
    let exported = match export_fdg_from_dump(&dump) {
        Ok(exported) => exported,
        Err(e) => {
            eprintln!(
                "lfd-stationctl: {} 不是可导出的 .ap4dump:{e}",
                input.display()
            );
            return ExitCode::FAILURE;
        }
    };
    if let Err(e) = std::fs::write(&output, &exported.fdg_bytes) {
        eprintln!("lfd-stationctl: 写入 {} 失败:{e}", output.display());
        return ExitCode::FAILURE;
    }

    println!(
        "已导出 {} → {}\n  config blob: {} 字节(来自槽位 {} 的备份)\n  .fdgprofile = 原始 config blob 本身,与 mac 项目空间站的格式互认",
        input.display(),
        output.display(),
        exported.config_len,
        exported.slot,
    );
    ExitCode::SUCCESS
}

fn print_usage() {
    println!(
        "lfd-stationctl {} —— Flydigi Apex 4 配置管理

用法:lfd-stationctl <子命令> [参数]

子命令(均标注安全级;危险操作执行前另有确认提示):
  install [--exec <路径>]
                   一次安装永久生效:udev 规则 + systemd 用户服务 + SDL 隐身;
                   root 步骤打印 fish 命令由你执行(详见 install --help)[安全]
  info             设备信息:型号/MAC/固件/电量(0–5 级,6=充电)/CPU/连接类型/传感器 [安全]
  status           守护进程状态一行版:在位/连接/电量/固件/报文率/IMU(经 daemon socket,
                   不直连设备,守护进程在跑即可)[安全]
  rumble <左> <右>  震动测试:左右马达各按 0–255 强度震一下,确认链路与马达健康 [安全]
  sleep [分钟]      查询/设置自动睡眠时间(分钟,0–255;省略参数 = 查询)。同一命令
                   在文档里兼称「手柄睡眠/屏幕睡眠」(手柄整体休眠、屏幕随之),按
                   同一设置处理,不另设 screen 子命令(裁决见 docs/verified.md U6)[安全]
  mode [xinput|dinput]
                   USB 模式切换:无参显示当前模式;xinput 切成通用 Xbox 360 手柄
                   (他机即插即用,无陀螺仪/背键/配置档);dinput 切回本套件全功能
                   形态(守护进程自动接管)(详见 mode --help)[安全,切换触发重枚举]
  led <预设>        灯效设置:on/breath/gradient/rainbow/off/default,立即生效、断电不保持(详见 led --help)[安全]
  keymap show [槽]
                   按键映射查看:32 键逐行渲染 target(本体/重映射到 X/宏/键鼠)
                   与连发状态;纯读 [安全]
  keymap set <键> <目标> [--turbo press|click --freq N] [--slot 0-7] [--yes]
                   改单键映射:目标 = identity(本体)|键名/键 id(重映射)|macro(宏)|
                   keymouse(键鼠);--turbo 连发(press 按住/click 点击/off 关);
                   先 diff 后 --yes 才写(详见 keymap --help)[需确认]
  macro show [槽]
                   宏查看:逐个渲染绑定键/使能(none/once/press/click)与动作
                   时间线(t_ms → 键 → 按下/松开);纯读 [安全]
  macro write <JSON 文件> [--slot 0-7] [--yes]
                   写入宏:严格解析 JSON(≤5 宏 × ≤64 步,t_ms 为 10ms 整倍数),
                   按绑定键 upsert;不自动改键表 target(输出会提醒需
                   keymap set <键> macro);先 diff 后 --yes 才写(详见 macro --help)[需确认]
  config dump [槽位] [文件]
                   导出配置档备份:790B config blob + 500B LED blob + 元数据(格式见 docs/dump-format.md);
                   槽位 0–3 = 手柄配置档、4–7 = NS 模式,默认 0;文件省略时用
                   apex4-config-槽位-时间戳.ap4dump;建议拿到新手柄先 dump 一份留作
                   出厂基线(restore --factory 依赖它)[纯读,无风险]
  config restore [--factory] <文件> [--slot 0-7] [--yes]
                   恢复配置:先 diff 当前与备份,--yes 才写入;--factory = 出厂基线
                   回写(k2 无设备端恢复出厂命令,基线自备)[需确认]
  config save [--slot 0-7] [--yes]
                   保存到 flash(05 50 03):断电保持;不保存则断电丢失
                   [二次确认:--yes 是第二道,第一道是写入时的 --yes]
  config title get [槽]
                   读配置档标题(UTF-16LE,≤10 码元) [安全]
  config title set <槽> <名> [--yes]
                   改配置档标题:先 diff 后 --yes 才写;只动标题 20 字节,
                   断电丢失需另 save [需确认]
  config use <槽>  切换激活配置档:灯效/映射立即跟随;即时生效、不涉及
                   blob 写、无需 save(0–3 手柄档,4–7 NS 档) [安全]
  config list      列出 8 槽标题 + 当前激活标记(自动维持读序纪律) [安全]
  config import-fdg <.fdgprofile> [槽位] [输出]
                   社区配置档导入:.fdgprofile(原始 config blob,v3.0=790B/v3.1=840B,
                   按头识别)包成可 restore 的 .ap4dump;纯文件转换不连设备。
                   限制:.fdgprofile 不含灯效数据,LED 段为出厂默认渐变;仅支持
                   Apex 4 的配置档(其他飞智型号未验证)[纯文件操作]
  config export-fdg <.ap4dump> [输出]
                   社区配置档导出:取出备份档的 config blob 存为 .fdgprofile,
                   与 mac 项目空间站的格式互认;纯文件转换不连设备 [纯文件操作]",
        env!("CARGO_PKG_VERSION")
    );
}

fn print_config_usage() {
    println!("{}", config_usage());
}
