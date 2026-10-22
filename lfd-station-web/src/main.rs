//! `lfd-station-web` 面板入口:解析参数 → 校验绑定地址 → 起服务。

use std::process::ExitCode;

use lfd_station_web::bind::resolve_bind;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        print_usage();
        return ExitCode::SUCCESS;
    }
    match resolve_bind(&args) {
        Ok(addr) => {
            println!("lfd-station-web: 绑定 {addr}(服务接线在后续切片)");
            ExitCode::SUCCESS
        }
        Err(message) => {
            eprintln!("lfd-station-web: {message}");
            print_usage();
            ExitCode::FAILURE
        }
    }
}

fn print_usage() {
    println!(
        "用法:lfd-station-web [--addr <ip>] [--port <端口>] [--allow-non-loopback]

本地 Web 面板:浏览器打开状态/灯效/震动测试页。默认只绑
127.0.0.1:19830(无鉴权,严禁暴露到局域网);--addr 换绑定时,
非 loopback 地址必须显式加 --allow-non-loopback 才会启动。"
    );
}
