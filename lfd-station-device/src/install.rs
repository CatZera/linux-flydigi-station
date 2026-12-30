//! 安装形态(工单 08):一次安装、永久生效的部署半边。
//!
//! 内容三件套:udev 规则(编号 < 73,uaccess tag 由 systemd
//! 73-seat-late.rules 消费;覆盖物理 hidraw、/dev/uhid 与虚拟 DualSense
//! 子设备)、systemd 用户服务(插上自动工作)、environment.d 的 SDL
//! 隐身配置(内容单一来源在 [`crate::hide`])。规则结构移植自
//! flydigi-apex4-linux(其规则文件 CC0-1.0、install.sh MIT)。
//!
//! 用户侧文件(服务单元、environment.d)由 [`install_user_files`] 落位;
//! udev 规则与 uhid 模块加载需要 root,安装器只暂存规则副本并给出
//! fish 语法的指引(`lfd-stationctl install`)。

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// udev 规则文件名。编号必须 < 73:uaccess tag 由 systemd 自己的
/// 73-seat-late.rules 消费,编号 99- 的文件等于静默无效。
pub const UDEV_RULES_NAME: &str = "72-lfd-stationd.rules";

/// systemd 用户服务名(`systemctl --user enable lfd-stationd` 依赖它)。
pub const SERVICE_NAME: &str = "lfd-stationd.service";

/// udev 规则全文(与 `assets/72-lfd-stationd.rules` 同一文件,include 进
/// 二进制,`lfd-stationctl install` 暂存出来供 sudo cp)。
pub fn udev_rules() -> &'static str {
    include_str!("../assets/72-lfd-stationd.rules")
}

/// 服务单元模板里的 ExecStart 占位符(用 `@BIN@` 而不是 `%…%`,
/// 避开 systemd 自身的 % 说明符)。
const BIN_PLACEHOLDER: &str = "@BIN@";

/// 服务单元全文:模板(与 `assets/lfd-stationd.service` 同一文件)把
/// ExecStart 占位符替换成守护进程的绝对路径。
pub fn systemd_unit(exec: &str) -> String {
    include_str!("../assets/lfd-stationd.service").replace(BIN_PLACEHOLDER, exec)
}

/// 写用户侧两份文件(无需 root):`<config_home>/systemd/user/` 下的
/// 服务单元与 `<config_home>/environment.d/` 下的 SDL 隐身配置。
///
/// 幂等:同名覆盖、隐身配置不产生副本——重装/升级不破坏授权与自启。
/// 返回写出的路径(顺序:服务单元、隐身配置)。
pub fn install_user_files(config_home: &Path, exec: &str) -> io::Result<Vec<PathBuf>> {
    let unit_dir = config_home.join("systemd/user");
    fs::create_dir_all(&unit_dir)?;
    let unit = unit_dir.join(SERVICE_NAME);
    fs::write(&unit, systemd_unit(exec))?;
    let hide_conf = crate::hide::ensure_hidden(&config_home.join("environment.d"))?;
    Ok(vec![unit, hide_conf])
}

/// 把 udev 规则暂存到数据目录,供需要 root 的 `sudo cp` 使用
/// (安装里唯一需要提权的一步,由用户照 fish 指引自己执行)。
pub fn stage_udev_rule(data_home: &Path) -> io::Result<PathBuf> {
    fs::create_dir_all(data_home)?;
    let staged = data_home.join(UDEV_RULES_NAME);
    fs::write(&staged, udev_rules())?;
    Ok(staged)
}

/// XDG 目录解析:显式值(按规范只有绝对路径才算)> `$HOME` 下的
/// 传统位置;两者都没有时报错,不悄悄写进奇怪的位置。
pub fn xdg_home(
    explicit: Option<&Path>,
    home: Option<&Path>,
    home_suffix: &str,
) -> io::Result<PathBuf> {
    if let Some(explicit) = explicit.filter(|path| path.is_absolute()) {
        return Ok(explicit.to_path_buf());
    }
    match home {
        Some(home) => Ok(home.join(home_suffix)),
        None => Err(io::Error::other(
            "无法确定用户目录:$XDG 与 $HOME 都没有设置",
        )),
    }
}

/// 配置目录(`$XDG_CONFIG_HOME`,否则 `~/.config`)——服务单元与
/// environment.d 的落位点。
pub fn default_config_home() -> io::Result<PathBuf> {
    xdg_home(
        std::env::var_os("XDG_CONFIG_HOME")
            .as_deref()
            .map(Path::new),
        std::env::var_os("HOME").as_deref().map(Path::new),
        ".config",
    )
}

/// 数据目录(`$XDG_DATA_HOME`,否则 `~/.local/share`)——udev 规则
/// 副本的暂存点。
pub fn default_data_home() -> io::Result<PathBuf> {
    xdg_home(
        std::env::var_os("XDG_DATA_HOME").as_deref().map(Path::new),
        std::env::var_os("HOME").as_deref().map(Path::new),
        ".local/share",
    )
}
