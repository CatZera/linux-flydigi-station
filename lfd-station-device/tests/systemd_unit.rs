//! systemd 用户服务金样本 + 语法校验(工单 08)。
//!
//! 服务让手柄插入后自动开始工作:故意不等手柄(中继容忍缺席)、退出
//! 即重启(2 秒)。结构移植自 flydigi-apex4-linux 的
//! systemd/flydigi-apex4.service(MIT)。
//!
//! 有 systemd-analyze 时用 `systemd-analyze verify` 做真实语法校验,
//! 工具缺失则跳过。

use std::fs;
use std::path::PathBuf;
use std::process::Command;

use lfd_station_device::install::{SERVICE_NAME, systemd_unit};

#[test]
fn unit_runs_the_daemon_and_recovers_from_exit() {
    let unit = systemd_unit("/usr/local/bin/lfd-stationd");
    // ExecStart 指向安装时解析出的守护进程绝对路径,占位符替换干净
    assert!(
        unit.contains("ExecStart=/usr/local/bin/lfd-stationd"),
        "ExecStart 应指向守护进程:\n{unit}"
    );
    assert!(!unit.contains("@BIN@"), "占位符必须替换干净:\n{unit}");
    // 崩溃/被杀后自动拉起(拔插恢复的兜底,主路径是中继自身的容忍)
    assert!(unit.contains("Restart=always"));
    assert!(unit.contains("RestartSec=2"));
    // 用户服务随登录自启,插上手柄即有中继
    assert!(unit.contains("WantedBy=default.target"));
    assert!(unit.contains("Description="), "要有可读描述");
}

#[test]
fn unit_name_matches_the_enable_command() {
    // systemctl --user enable lfd-stationd 依赖这个名字
    assert_eq!(SERVICE_NAME, "lfd-stationd.service");
}

#[test]
fn systemd_analyze_verify_accepts_the_unit() {
    let Some(analyze) = find_tool("systemd-analyze") else {
        eprintln!("跳过:systemd-analyze 不在 PATH,语法校验未运行");
        return;
    };
    let dir = std::env::temp_dir().join(format!("lfd-stationd-unit-verify-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    // ExecStart 用一个真实存在的可执行文件,verify 会检查它的存在性
    let file = dir.join(SERVICE_NAME);
    fs::write(&file, systemd_unit("/usr/bin/true")).unwrap();

    let output = Command::new(&analyze)
        .arg("verify")
        .arg(&file)
        .output()
        .unwrap();
    let report = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let _ = fs::remove_dir_all(&dir);
    assert!(
        output.status.success(),
        "systemd-analyze verify 应通过安装的服务单元:\n{report}"
    );
}

/// 在 PATH 里找工具;找不到返回 None(该检查尽力而为)。
fn find_tool(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(name))
        .find(|candidate| candidate.is_file())
}
