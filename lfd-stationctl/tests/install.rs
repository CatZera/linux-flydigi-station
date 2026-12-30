//! `lfd-stationctl install` 接缝测试(工单 08):传入目录与可执行文件,
//! 断言落位的文件与打印的指引。root 步骤不代跑,指引按 fish 语法
//! 给出(本机 shell 约定)。

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use lfd_stationctl::install::{resolve_exec_in, run_install};
use lfd_station_device::install::{SERVICE_NAME, UDEV_RULES_NAME};

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "lfd-stationctl-install-{tag}-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// 造一个可执行文件(模拟装好的守护进程)。
fn fake_exec(dir: &Path, name: &str) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, b"#!/bin/sh\nexit 0\n").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    path
}

#[test]
fn install_writes_user_files_stages_rule_and_prints_fish_root_steps() {
    let config_home = temp_dir("cfg");
    let data_home = temp_dir("data");
    let exec = "/usr/local/bin/lfd-stationd";

    let summary = run_install(&config_home, &data_home, exec).unwrap();

    // 用户侧两份文件落位
    let unit = config_home.join("systemd/user").join(SERVICE_NAME);
    let env = config_home
        .join("environment.d")
        .join("lfd-stationd-hide.conf");
    assert!(unit.is_file(), "服务单元应写入 {}", unit.display());
    assert!(env.is_file(), "隐身配置应写入 {}", env.display());
    assert!(fs::read_to_string(&unit).unwrap().contains(exec));
    // 规则副本暂存好,供 sudo cp
    let staged = data_home.join(UDEV_RULES_NAME);
    assert!(staged.is_file(), "规则应暂存 {}", staged.display());

    // 指引是 fish 语法,root 步骤逐条可复制
    assert!(summary.contains(&staged.display().to_string()));
    assert!(summary.contains("/etc/udev/rules.d/"), "要有规则目标路径");
    assert!(
        summary.contains("; and sudo udevadm control --reload"),
        "fish 链式命令:\n{summary}"
    );
    // misc 必须带:/dev/uhid 在 misc 子系统,漏掉则规则到下次重启才生效
    assert!(summary.contains("--subsystem-match=misc"));
    assert!(
        summary.contains("--subsystem-match=hidraw") && summary.contains("--subsystem-match=input"),
        "触发要覆盖 input 与 hidraw:\n{summary}"
    );
    // uhid 模块加载(现在 + 开机)
    assert!(summary.contains("modprobe uhid"));
    assert!(summary.contains("/etc/modules-load.d/uhid.conf"));
    // 启用服务的命令
    assert!(summary.contains("systemctl --user enable --now lfd-stationd"));
}

#[test]
fn resolve_exec_prefers_explicit_then_sibling_then_path() {
    let dir = temp_dir("resolve");
    let given = fake_exec(&dir, "custom-lfd-stationd");
    let sibling = fake_exec(&dir, "lfd-stationd");
    let current_exe = dir.join("lfd-stationctl");

    // 显式 --exec 最高优先
    let resolved = resolve_exec_in(Some(&given.display().to_string()), None, None).unwrap();
    assert_eq!(resolved, given);
    // 其次:当前 CLI 旁边的兄弟(cargo install 把两个二进制放同一目录)
    let resolved = resolve_exec_in(None, Some(&current_exe), None).unwrap();
    assert_eq!(resolved, sibling);
    // 最后:PATH 里找
    let bin_dir = temp_dir("path");
    let on_path = fake_exec(&bin_dir, "lfd-stationd");
    let path_var =
        std::env::join_paths(["/nonexistent-dir-first".as_ref(), bin_dir.as_path()]).unwrap();
    let resolved = resolve_exec_in(None, None, Some(path_var)).unwrap();
    assert_eq!(resolved, on_path);
}

#[test]
fn resolve_exec_rejects_missing_explicit_and_reports_when_nowhere() {
    let dir = temp_dir("reject");
    // 显式给的路径不存在:直接报错,不悄悄落到别处
    let err = resolve_exec_in(Some("/nonexistent/lfd-stationd"), None, None).unwrap_err();
    assert!(
        err.to_string().contains("--exec"),
        "提示用 --exec 指定:{err}"
    );
    // 哪里都没有:人话报错
    let err = resolve_exec_in(None, Some(&dir.join("lfd-stationctl")), None).unwrap_err();
    assert!(
        err.to_string().contains("--exec"),
        "提示用 --exec 指定:{err}"
    );
}
