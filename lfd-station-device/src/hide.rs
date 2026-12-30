//! SDL 隐身:物理 Apex 4 默认对 SDL 游戏不可见(spec 用户故事 13)。
//!
//! 机制是 environment.d 的 ignore hint(SDL2/SDL3 两种拼写都写,内容
//! 移植自 flydigi-apex4-linux 的 `env/apex4-ds5.conf`)。守护进程启动时
//! [`ensure_hidden`] 保证它在位(自愈:被删掉后服务一重启就回来),
//! `--no-hide` 走 [`ensure_visible`] 移除它(调试物理手柄的路径,工单 08)。
//!
//! 注意 environment.d 只影响 systemd 用户会话里**之后**启动的进程:
//! 已在运行的 Steam 需要重启才会应用。

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// environment.d 里的隐身配置文件名(按这个名字精确写出/移除)。
pub const CONF_NAME: &str = "lfd-stationd-hide.conf";

/// 隐身配置全文。两条赋值是金样本:覆盖 SDL 找手柄的两条路径
/// (udev/evdev 枚举与它自己的 hidraw 扫描),Steam Input 保持开启,
/// 不需要每游戏启动参数。
fn conf() -> &'static str {
    "\
# 对 SDL 隐藏物理 Flydigi Apex 4(04b4:2412),游戏只看到虚拟 DualSense Edge。
#
# 两种拼写都要写:SDL3 改了 hint 名,应用不认识的那个会被忽略,
# 少一个就会有一半 SDL 程序看到双重输入。
#
# 只对 systemd 用户会话里之后启动的进程生效:已在运行的 Steam 要重启
# 才会应用。撤销:删除本文件并重启 Steam,或以 `lfd-stationd --no-hide`
# 启动一次守护进程(见 docs/verified.md 的待实机验证项)。
SDL_JOYSTICK_IGNORE_DEVICES=0x04b4/0x2412
SDL_GAMECONTROLLER_IGNORE_DEVICES=0x04b4/0x2412
"
}

/// 隐身配置内容(安装器与守护进程共用的单一来源)。
pub fn conf_content() -> &'static str {
    conf()
}

/// 确保隐身在位:目录缺失则建,文件缺失或内容不符则(重)写。
///
/// 幂等:内容一致时不动文件,重装/服务重启不产生副本。
pub fn ensure_hidden(environment_d_dir: &Path) -> io::Result<PathBuf> {
    let path = environment_d_dir.join(CONF_NAME);
    if fs::read(&path).is_ok_and(|current| current == conf().as_bytes()) {
        return Ok(path);
    }
    fs::create_dir_all(environment_d_dir)?;
    fs::write(&path, conf())?;
    Ok(path)
}

/// 撤销隐身(`--no-hide`):移除配置文件;本来就没有则安静成功。
pub fn ensure_visible(environment_d_dir: &Path) -> io::Result<()> {
    match fs::remove_file(environment_d_dir.join(CONF_NAME)) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err),
    }
}
