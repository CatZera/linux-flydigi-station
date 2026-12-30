//! `lfd-station-web` 面板入口:解析参数 → 校验绑定地址 → 起服务。

use std::process::ExitCode;
use std::sync::Arc;

use lfd_station_web::bind::resolve_bind;
use lfd_station_web::server::{DaemonSocket, UnixDaemonSocket, run};

#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        print_usage();
        return ExitCode::SUCCESS;
    }
    let addr = match resolve_bind(&args) {
        Ok(addr) => addr,
        Err(message) => {
            eprintln!("lfd-station-web: {message}");
            print_usage();
            return ExitCode::FAILURE;
        }
    };
    let socket: Arc<dyn DaemonSocket> =
        Arc::new(UnixDaemonSocket::new(lfd_station_protocol::ipc::socket_path()));
    match run(addr, socket).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("lfd-station-web: 面板服务退出:{err}");
            ExitCode::FAILURE
        }
    }
}

fn print_usage() {
    println!(
        "用法:lfd-station-web [--addr <ip>] [--port <端口>] [--allow-non-loopback]

本地 Web 面板:浏览器打开状态/灯效/震动测试页。默认只绑
127.0.0.1:19830(无鉴权,严禁暴露到局域网);--addr 换绑定时,
非 loopback 地址必须显式加 --allow-non-loopback 才会启动。

面板经 lfd-stationd 的 Unix socket 与设备通信:守护进程需在运行
(systemctl --user start lfd-stationd),手柄插上即显示状态。"
    );
}
