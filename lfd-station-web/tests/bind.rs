//! bind 接缝(M4-3 工单 02):面板绑定地址的安全默认。
//!
//! 面板无鉴权,只应监听 loopback(spec User Story 5):默认
//! 127.0.0.1:19830;`--addr`/`--port` 可改,但非 loopback 地址必须
//! 显式传 `--allow-non-loopback` 才放行,否则启动即拒。纯函数注入
//! 参数,不碰进程环境、不真绑端口。

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use lfd_station_web::bind::{DEFAULT_PORT, resolve_bind};

fn arg(words: &[&str]) -> Vec<String> {
    words.iter().map(ToString::to_string).collect()
}

#[test]
fn defaults_to_loopback_19830() {
    assert_eq!(
        resolve_bind(&[]).unwrap(),
        SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), DEFAULT_PORT)
    );
}

#[test]
fn port_flag_overrides_only_the_port() {
    assert_eq!(
        resolve_bind(&arg(&["--port", "8080"])).unwrap(),
        SocketAddr::from(([127, 0, 0, 1], 8080))
    );
}

#[test]
fn addr_flag_accepts_loopback_variants_without_the_escape_flag() {
    // 127.0.0.0/8 全段与 ::1 都是 loopback,默认放行
    assert_eq!(
        resolve_bind(&arg(&["--addr", "127.0.0.2"])).unwrap(),
        SocketAddr::new(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 2)), DEFAULT_PORT)
    );
    assert_eq!(
        resolve_bind(&arg(&["--addr", "::1"])).unwrap(),
        SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), DEFAULT_PORT)
    );
}

#[test]
fn rejects_non_loopback_without_the_explicit_escape_flag() {
    for host in ["0.0.0.0", "192.168.1.5", "::"] {
        let err = resolve_bind(&arg(&["--addr", host])).unwrap_err();
        assert!(
            err.contains("--allow-non-loopback"),
            "{host} 的拒绝理由必须指出显式开关:{err}"
        );
    }
}

#[test]
fn allows_non_loopback_with_the_explicit_escape_flag() {
    assert_eq!(
        resolve_bind(&arg(&["--addr", "0.0.0.0", "--allow-non-loopback"])).unwrap(),
        SocketAddr::from(([0, 0, 0, 0], DEFAULT_PORT))
    );
}

#[test]
fn rejects_bad_values_and_unknown_flags() {
    // 端口:0 与 65536、非数字都拒绝
    assert!(resolve_bind(&arg(&["--port", "0"])).is_err());
    assert!(resolve_bind(&arg(&["--port", "65536"])).is_err());
    assert!(resolve_bind(&arg(&["--port", "abc"])).is_err());
    // 地址:主机名不解析(只收 IP 字面量,避免 DNS 意外)、缺值拒绝
    assert!(resolve_bind(&arg(&["--addr", "localhost"])).is_err());
    assert!(resolve_bind(&arg(&["--addr"])).is_err());
    assert!(resolve_bind(&arg(&["--port"])).is_err());
    // 未知参数与把开关当值用都拒绝
    assert!(resolve_bind(&arg(&["--verbose"])).is_err());
    assert!(resolve_bind(&arg(&["--allow-non-loopback", "--addr", "0.0.0.0"])).is_ok());
}
