//! 守护进程命令行(工单 08):默认隐身物理手柄,`--no-hide` 关闭。

/// 解析后的守护进程选项。
#[derive(Debug, PartialEq)]
pub struct Options {
    /// 启动时确保 environment.d 的 SDL ignore hint 在位(默认 true,
    /// spec 用户故事 13);`--no-hide` 置 false,改为移除它(故事 14)。
    pub hide: bool,
    /// `--help` / `-h`:打印用法后退出。
    pub help: bool,
}

/// 解析参数。未知参数报错并点名;help 与其他参数共存时 help 优先
/// (main 接线在 help 时打印用法直接退出)。
pub fn parse_args(args: &[String]) -> Result<Options, String> {
    let mut options = Options {
        hide: true,
        help: false,
    };
    for arg in args {
        match arg.as_str() {
            "--no-hide" => options.hide = false,
            "--help" | "-h" => options.help = true,
            other => {
                return Err(format!(
                    "无法识别的参数:{other}(可用:--no-hide;详见 --help)"
                ));
            }
        }
    }
    Ok(options)
}
