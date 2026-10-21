//! 守护进程命令行接缝测试(工单 08):默认隐身物理手柄,`--no-hide`
//! 关闭(调试物理手柄的路径)。

use lfd_stationd::cli::parse_args;

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

#[test]
fn default_is_hide_the_physical_pad() {
    let options = parse_args(&args(&[])).unwrap();
    assert!(
        options.hide,
        "默认隐身(spec 用户故事 13:游戏只看到虚拟手柄)"
    );
    assert!(!options.help);
}

#[test]
fn no_hide_turns_hiding_off() {
    let options = parse_args(&args(&["--no-hide"])).unwrap();
    assert!(!options.hide, "--no-hide 关闭隐身(用户故事 14)");
}

#[test]
fn help_flag_is_recognized_in_both_spellings() {
    assert!(parse_args(&args(&["--help"])).unwrap().help);
    assert!(parse_args(&args(&["-h"])).unwrap().help);
    // help 与其他参数共存时 help 优先(打印用法后退出)
    assert!(parse_args(&args(&["--no-hide", "--help"])).unwrap().help);
}

#[test]
fn unknown_argument_is_rejected_with_the_offender_named() {
    let err = parse_args(&args(&["--bogus"])).unwrap_err();
    assert!(err.contains("--bogus"), "错误信息要点名参数:{err}");
}
