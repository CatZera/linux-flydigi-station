//! `lfd-stationctl install`(工单 08):一次安装、永久生效。
//!
//! 用户侧文件(服务单元、environment.d 隐身)直接落位;需要 root 的
//! udev 规则与 uhid 模块加载不代跑——暂存规则副本,打印 fish 语法的
//! 指引让用户自己执行。启用服务(`systemctl --user enable --now`)由
//! main 接线尝试执行,这里只产出文本。

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};

use lfd_station_device::install as pkg;

/// 安装:写用户侧文件 + 暂存 udev 规则,返回给用户看的完整指引
/// (含 fish 语法的 root 步骤)。
///
/// 纯文件操作 + 文本生成,不执行任何命令——对着临时目录测试。
pub fn run_install(config_home: &Path, data_home: &Path, exec: &str) -> io::Result<String> {
    pkg::install_user_files(config_home, exec)?;
    let staged = pkg::stage_udev_rule(data_home)?;
    Ok(summary(config_home, &staged, exec))
}

/// 解析守护进程可执行文件:`--exec` 显式指定 > 当前 CLI 旁边的兄弟
/// (cargo install 把 lfd-stationd/lfd-stationctl 放同一目录)> PATH 查找。
pub fn resolve_exec(explicit: Option<&str>) -> io::Result<PathBuf> {
    resolve_exec_in(
        explicit,
        std::env::current_exe().ok().as_deref(),
        std::env::var_os("PATH"),
    )
}

/// 全注入版本(测试边界:显式路径、当前可执行、PATH 变量)。
pub fn resolve_exec_in(
    explicit: Option<&str>,
    current_exe: Option<&Path>,
    path_var: Option<OsString>,
) -> io::Result<PathBuf> {
    if let Some(given) = explicit {
        let path = PathBuf::from(given);
        if path.is_file() {
            return Ok(path);
        }
        return Err(io::Error::other(format!(
            "--exec 指定的 {given} 不存在(要指向 lfd-stationd 守护进程本体)"
        )));
    }
    if let Some(exe) = current_exe {
        let sibling = exe.parent().unwrap_or(Path::new("")).join("lfd-stationd");
        if sibling.is_file() {
            return Ok(sibling);
        }
    }
    if let Some(paths) = path_var
        && let Some(found) = std::env::split_paths(&paths)
            .map(|dir| dir.join("lfd-stationd"))
            .find(|candidate| candidate.is_file())
    {
        return Ok(found);
    }
    Err(io::Error::other(
        "找不到 lfd-stationd 可执行文件:用 --exec <路径> 指定(它应与 lfd-stationctl 一起安装)",
    ))
}

/// 安装结果与 root 步骤指引。root 步骤按 fish 语法(`; and` 链接),
/// 逐行可直接粘贴。
fn summary(config_home: &Path, staged: &Path, exec: &str) -> String {
    let unit = config_home.join("systemd/user").join(pkg::SERVICE_NAME);
    let hide_conf = config_home.join("environment.d/lfd-stationd-hide.conf");
    format!(
        "安装完成。用户侧文件(无需 root,已写入):
  服务单元:{unit}(ExecStart={exec})
  SDL 隐身:{hide_conf}
    物理手柄对游戏隐藏,只看到虚拟 DualSense Edge;只对之后启动的
    进程生效,Steam 需重启。撤销:删除该文件并重启 Steam,或
    `lfd-stationd --no-hide` 启动一次守护进程。
  udev 规则副本:{staged}

还需要两步 root 操作(fish 语法,逐行执行):
  sudo cp {staged} /etc/udev/rules.d/{rules_name}; and sudo udevadm control --reload; and sudo udevadm trigger --subsystem-match=input --subsystem-match=hidraw --subsystem-match=misc
  sudo modprobe uhid; and echo uhid | sudo tee /etc/modules-load.d/uhid.conf
(misc 必须带:/dev/uhid 在 misc 子系统,漏掉则规则到下次重启才生效;
modules-load.d 让 uhid 开机自加载。)

启用服务(fish):systemctl --user enable --now lfd-stationd
状态:systemctl --user status lfd-stationd;日志:journalctl --user -u lfd-stationd -f",
        unit = unit.display(),
        hide_conf = hide_conf.display(),
        staged = staged.display(),
        rules_name = pkg::UDEV_RULES_NAME,
    )
}
