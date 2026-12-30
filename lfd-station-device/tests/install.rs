//! 安装器文件落位接缝(工单 08):传入目录,断言写出的文件名与内容。
//! 重装幂等是验收项(升级软件包不破坏授权):同名覆盖、不产生副本。

use std::fs;
use std::path::{Path, PathBuf};

use lfd_station_device::hide;
use lfd_station_device::install::{
    SERVICE_NAME, UDEV_RULES_NAME, install_user_files, stage_udev_rule, systemd_unit, udev_rules,
    xdg_home,
};

fn temp_dir(tag: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("lfd-stationd-install-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn install_writes_unit_and_hide_conf_under_config_home() {
    let config_home = temp_dir("user-files");
    let written = install_user_files(&config_home, "/usr/local/bin/lfd-stationd").unwrap();

    assert_eq!(written.len(), 2, "用户侧就两个文件:服务单元 + 隐身配置");
    let unit = config_home.join("systemd/user").join(SERVICE_NAME);
    let env = config_home.join("environment.d").join(hide::CONF_NAME);
    assert_eq!(written, vec![unit.clone(), env.clone()]);

    assert_eq!(
        fs::read_to_string(&unit).unwrap(),
        systemd_unit("/usr/local/bin/lfd-stationd"),
        "服务单元 = 模板替换 ExecStart"
    );
    assert_eq!(
        fs::read_to_string(&env).unwrap(),
        hide::conf_content(),
        "隐身配置来自 hide 模块单一来源(SDL2/SDL3 双拼写)"
    );
}

#[test]
fn reinstall_overwrites_in_place_without_breaking_anything() {
    let config_home = temp_dir("reinstall");
    install_user_files(&config_home, "/old/bin/lfd-stationd").unwrap();
    // 升级:守护进程换了路径,重装同名覆盖
    install_user_files(&config_home, "/new/bin/lfd-stationd").unwrap();

    assert_eq!(
        fs::read_to_string(config_home.join("systemd/user").join(SERVICE_NAME)).unwrap(),
        systemd_unit("/new/bin/lfd-stationd")
    );
    let entries: Vec<_> = fs::read_dir(config_home.join("environment.d"))
        .unwrap()
        .collect();
    assert_eq!(entries.len(), 1, "重装不产生第二份隐身配置");
}

#[test]
fn stage_udev_rule_puts_a_copy_for_sudo_cp() {
    let data_home = temp_dir("stage");
    let staged = stage_udev_rule(&data_home).unwrap();
    assert_eq!(staged, data_home.join(UDEV_RULES_NAME));
    assert_eq!(fs::read_to_string(&staged).unwrap(), udev_rules());
}

#[test]
fn xdg_home_prefers_absolute_explicit_then_home_fallback() {
    let home = Path::new("/home/pad-player");
    // 显式的绝对路径直接用
    assert_eq!(
        xdg_home(Some(Path::new("/cfg/custom")), Some(home), ".config").unwrap(),
        PathBuf::from("/cfg/custom")
    );
    // XDG 规范:显式值必须是绝对路径,相对值按未设置处理
    assert_eq!(
        xdg_home(
            Some(Path::new("relative/does/not/count")),
            Some(home),
            ".config"
        )
        .unwrap(),
        home.join(".config")
    );
    assert_eq!(
        xdg_home(None, Some(home), ".local/share").unwrap(),
        home.join(".local/share")
    );
    // 连 HOME 都没有:报错而不是写进奇怪的位置
    assert!(xdg_home(None, None, ".config").is_err());
}
