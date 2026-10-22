//! 绑定地址解析与安全默认(M4-3 工单 02)。
//!
//! 面板无鉴权,只应监听 loopback(spec User Story 5):默认
//! `127.0.0.1:19830`;`--addr <ip>` / `--port <端口>` 可改,但非
//! loopback 地址必须显式传 `--allow-non-loopback` 才放行——纯函数
//! 注入参数,不读进程环境。

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

/// 默认端口(第三方常用段,无特殊含义,可用即改)。
pub const DEFAULT_PORT: u16 = 19830;

/// 默认主机:仅本机回环。
pub const DEFAULT_HOST: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

/// 解析命令行参数为最终绑定地址;人话错误,不 panic。
pub fn resolve_bind(args: &[String]) -> Result<SocketAddr, String> {
    let mut host = DEFAULT_HOST;
    let mut port = DEFAULT_PORT;
    let mut allow_non_loopback = false;

    let mut rest = args.iter().map(String::as_str).collect::<Vec<&str>>();
    while let Some(arg) = rest.first().copied() {
        rest.remove(0);
        match arg {
            "--allow-non-loopback" => allow_non_loopback = true,
            "--addr" => {
                host = parse_ip(&mut rest, "--addr")?;
            }
            "--port" => {
                port = parse_port(&mut rest)?;
            }
            other => {
                return Err(format!(
                    "未知参数 {other:?}(可用:--addr <ip>、--port <端口>、--allow-non-loopback)"
                ));
            }
        }
    }

    if !host.is_loopback() && !allow_non_loopback {
        return Err(format!(
            "拒绝绑定非 loopback 地址 {host}:面板无鉴权,只应本机访问;\
             确要开放请显式加 --allow-non-loopback"
        ));
    }
    Ok(SocketAddr::new(host, port))
}

/// 取一个参数值并解析成 IP 字面量(主机名不解析——DNS 解析出的地址
/// 不可见,安全默认无从谈起)。
fn parse_ip(rest: &mut Vec<&str>, flag: &str) -> Result<IpAddr, String> {
    let value = rest
        .first()
        .copied()
        .ok_or(format!("{flag} 需要一个 IP 字面量(如 127.0.0.1)"))?;
    rest.remove(0);
    value
        .parse()
        .map_err(|_| format!("{flag} 需要一个 IP 字面量(如 127.0.0.1),实际 {value:?}"))
}

/// 取一个参数值并解析成 1–65535 的端口。
fn parse_port(rest: &mut Vec<&str>) -> Result<u16, String> {
    let value = rest
        .first()
        .copied()
        .ok_or("--port 需要一个 1–65535 的端口号")?;
    rest.remove(0);
    let port = value
        .parse::<u16>()
        .map_err(|_| format!("--port 需要一个 1–65535 的端口号,实际 {value:?}"))?;
    if port == 0 {
        return Err(format!("--port 需要一个 1–65535 的端口号,实际 {value:?}"));
    }
    Ok(port)
}
