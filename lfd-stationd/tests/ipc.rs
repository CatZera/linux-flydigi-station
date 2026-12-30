//! ipc 接缝(M4-3 工单 01):daemon Unix socket 的路径解析。
//!
//! 与仲裁锁同一路径风格(docs/arbitration.md):优先
//! `$XDG_RUNTIME_DIR/lfd-station.sock`(systemd 用户会话的 per-user
//! tmpfs),无 XDG_RUNTIME_DIR 时退到 `/tmp/lfd-station-<uid>.sock`。
//! 路径由参数注入,不读进程环境——测试不碰真环境。

use std::ffi::OsString;
use std::path::PathBuf;

use lfd_stationd::ipc::{Request, Response, socket_path_for};

#[test]
fn prefers_the_xdg_runtime_dir_socket() {
    assert_eq!(
        socket_path_for(Some(OsString::from("/run/user/1000")), 1000),
        PathBuf::from("/run/user/1000/lfd-station.sock")
    );
}

#[test]
fn falls_back_to_tmp_with_the_uid_when_no_xdg_runtime_dir() {
    assert_eq!(
        socket_path_for(None, 1000),
        PathBuf::from("/tmp/lfd-station-1000.sock")
    );
}

// ---------------------------------------------------------------------------
// 一行请求解析 / 一行响应渲染
// ---------------------------------------------------------------------------

#[test]
fn parses_status_and_info_requests() {
    assert_eq!(
        Request::parse(r#"{"type":"status"}"#).unwrap(),
        Request::Status
    );
    assert_eq!(Request::parse(r#"{"type":"info"}"#).unwrap(), Request::Info);
    // 未知类型/缺类型/坏 JSON 都是报错,不 panic
    assert!(Request::parse(r#"{"type":"disco"}"#).is_err());
    assert!(Request::parse("{}").is_err());
    assert!(Request::parse("not json").is_err());
    assert!(Request::parse(r#"{"type":"status"} extra"#).is_err());
}

#[test]
fn parses_led_requests_with_cli_equivalent_defaults() {
    let full = Request::parse(
        r##"{"type":"led","preset":"on","colors":["#ff0000","#00ff00"],"speed":30,"brightness":80,"slot":2}"##,
    )
    .unwrap();
    assert_eq!(
        full,
        Request::Led {
            preset: "on".into(),
            colors: vec!["#ff0000".into(), "#00ff00".into()],
            speed: Some(30),
            brightness: Some(80),
            slot: Some(2),
        }
    );

    // 最小请求:速度/亮度/槽缺省为 None,由执行层按 CLI 同款缺省(50/50/0)补齐
    let minimal = Request::parse(r#"{"type":"led","preset":"off"}"#).unwrap();
    assert_eq!(
        minimal,
        Request::Led {
            preset: "off".into(),
            colors: vec![],
            speed: None,
            brightness: None,
            slot: None,
        }
    );
}

#[test]
fn parses_rumble_requests_with_a_default_pulse() {
    let full =
        Request::parse(r#"{"type":"rumble","left":200,"right":100,"duration_ms":300}"#).unwrap();
    assert_eq!(
        full,
        Request::Rumble {
            left: 200,
            right: 100,
            duration_ms: Some(300),
        }
    );
    // 缺 duration_ms → None(由执行层按 CLI 的 RUMBLE_PULSE 500ms 补齐)
    let minimal = Request::parse(r#"{"type":"rumble","left":10,"right":20}"#).unwrap();
    assert_eq!(
        minimal,
        Request::Rumble {
            left: 10,
            right: 20,
            duration_ms: None,
        }
    );
    // 缺强度/超 u8 范围报错
    assert!(Request::parse(r#"{"type":"rumble","left":10}""#).is_err());
    assert!(Request::parse(r#"{"type":"rumble","left":256,"right":0}"#).is_err());
}

#[test]
fn parses_sleep_set_requests_with_minutes() {
    // 面板屏幕设置卡的落点:与 CLI sleep 同一对字节(05 F2 02 <t>),
    // 文档双称手柄/屏幕睡眠,socket 只提供设置(查询走 CLI 直连)
    assert_eq!(
        Request::parse(r#"{"type":"sleep_set","minutes":15}"#).unwrap(),
        Request::SleepSet { minutes: 15 }
    );
    // 缺 minutes / 越界(0–255 之外)报人话
    assert!(
        Request::parse(r#"{"type":"sleep_set"}"#)
            .unwrap_err()
            .contains("minutes")
    );
    assert!(Request::parse(r#"{"type":"sleep_set","minutes":256}"#).is_err());
    assert!(Request::parse(r#"{"type":"sleep_set","minutes":-1}"#).is_err());
}

#[test]
fn responses_render_as_one_json_line() {
    let ok = Response::Ok(serde_json::json!({ "schema": 1 }));
    assert_eq!(ok.to_line(), "{\"ok\":true,\"data\":{\"schema\":1}}\n");
    let err = Response::Err("设备不在位".into());
    assert_eq!(err.to_line(), "{\"ok\":false,\"error\":\"设备不在位\"}\n");
}

// ---------------------------------------------------------------------------
// socket 服务器:一问一答往返、陈旧文件替换、随停机清理
// ---------------------------------------------------------------------------

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use lfd_stationd::ipc::{IpcHandler, serve};

/// 假处理器:status 回固定快照,其余一律回人话错误。
struct FixedHandler;

impl IpcHandler for FixedHandler {
    fn handle(&self, request: Request) -> Response {
        match request {
            Request::Status => Response::Ok(serde_json::json!({ "schema": 1 })),
            other => Response::Err(format!("假件不执行 {other:?}")),
        }
    }
}

/// 独立临时目录(不引 tempfile):进程号 + 计数器唯一化,测试自清。
fn scratch_dir(tag: &str) -> PathBuf {
    static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "lfd-ipc-test-{}-{tag}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// 起一个服务器线程,返回(join 句柄、停机旗标、socket 路径)。
fn spawn_server(path: PathBuf) -> (thread::JoinHandle<()>, Arc<AtomicBool>, PathBuf) {
    let shutdown = Arc::new(AtomicBool::new(false));
    let handler: Arc<dyn IpcHandler> = Arc::new(FixedHandler);
    let flag = Arc::clone(&shutdown);
    let serve_path = path.clone();
    let handle = thread::spawn(move || {
        serve(&serve_path, handler, flag).expect("socket 服务必须可启动");
    });
    (handle, shutdown, path)
}

/// 连到服务器并发送一行请求,取回一行响应(带重试等待服务就绪)。
fn round_trip(path: &PathBuf, request: &str) -> String {
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut stream = loop {
        if let Ok(stream) = UnixStream::connect(path) {
            break stream;
        }
        assert!(Instant::now() < deadline, "socket 服务 5s 内未就绪");
        thread::sleep(Duration::from_millis(20));
    };
    stream.write_all(request.as_bytes()).unwrap();
    stream.write_all(b"\n").unwrap();
    let mut line = String::new();
    let mut reader = BufReader::new(stream);
    reader.read_line(&mut line).unwrap();
    line
}

#[test]
fn round_trips_a_status_request_and_rejects_bad_lines() {
    let dir = scratch_dir("roundtrip");
    let (handle, shutdown, path) = spawn_server(dir.join("s.sock"));

    assert_eq!(
        round_trip(&path, r#"{"type":"status"}"#),
        "{\"ok\":true,\"data\":{\"schema\":1}}\n"
    );
    // 坏请求也回一行 JSON 错误,连接不炸
    let bad = round_trip(&path, "not json");
    assert!(bad.starts_with("{\"ok\":false,\"error\":"), "{bad}");

    shutdown.store(true, Ordering::Relaxed);
    handle.join().expect("服务器线程干净退出");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn server_replaces_a_stale_socket_file_and_removes_it_on_exit() {
    let dir = scratch_dir("stale");
    let path = dir.join("s.sock");
    // 上一次崩溃留下的陈旧 socket 文件:下次启动必须替换而不是拒绝绑定
    std::fs::write(&path, b"stale").unwrap();

    let (handle, shutdown, path) = spawn_server(path);
    assert_eq!(
        round_trip(&path, r#"{"type":"status"}"#),
        "{\"ok\":true,\"data\":{\"schema\":1}}\n"
    );

    shutdown.store(true, Ordering::Relaxed);
    handle.join().expect("服务器线程干净退出");
    assert!(!path.exists(), "停机后 socket 文件必须被清理");
    std::fs::remove_dir_all(&dir).ok();
}
