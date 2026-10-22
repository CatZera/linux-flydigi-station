//! ipc 客户端接缝(M4-3 工单 02):CLI status 与 Web 面板共用的
//! 一问一答客户端。
//!
//! 起真 socket 服务(注入假处理器),客户端走完整 connect → 写一行 →
//! 读一行;守护进程不在时给一句人话,不堆 io 错误码。

use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Instant;

use lfd_stationd::ipc::{IpcHandler, Request, Response, client_round_trip, serve};
use lfd_stationd::json::Json;

/// 假处理器:status 回固定快照,其余回人话错误。
struct FixedHandler;

impl IpcHandler for FixedHandler {
    fn handle(&self, request: Request) -> Response {
        match request {
            Request::Status => Response::Ok(Json::obj(vec![("schema", Json::Num(1.0))])),
            other => Response::Err(format!("假件不执行 {other:?}")),
        }
    }
}

/// 独立临时目录(不引 tempfile):进程号 + 计数器唯一化,测试自清。
fn scratch_dir(tag: &str) -> PathBuf {
    static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "lfd-ipc-client-test-{}-{tag}-{}",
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

/// 等服务就绪(客户端与服务器同机,几毫秒内)。
fn wait_ready(path: &PathBuf) {
    let deadline = Instant::now() + std::time::Duration::from_secs(5);
    while UnixStream::connect(path).is_err() {
        assert!(Instant::now() < deadline, "socket 服务 5s 内未就绪");
        thread::sleep(std::time::Duration::from_millis(10));
    }
}

#[test]
fn round_trips_one_request_one_response() {
    let dir = scratch_dir("roundtrip");
    let (handle, shutdown, path) = spawn_server(dir.join("s.sock"));
    wait_ready(&path);

    let line = client_round_trip(&path, r#"{"type":"status"}"#).expect("一问一答必须成功");
    assert_eq!(line, "{\"ok\":true,\"data\":{\"schema\":1}}");

    // daemon 回的 ok:false(如手柄不在位)对客户端是成功的一行,由调用方解读
    let err_line = client_round_trip(&path, r#"{"type":"rumble","left":1,"right":1}"#)
        .expect("错误应答也是一行");
    assert!(
        err_line.starts_with("{\"ok\":false,\"error\":\"假件不执行"),
        "{err_line}"
    );

    shutdown.store(true, Ordering::Relaxed);
    handle.join().expect("服务器线程干净退出");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn daemon_absent_is_a_plain_chinese_error() {
    let missing = scratch_dir("absent").join("nope.sock");
    let err = client_round_trip(&missing, r#"{"type":"status"}"#).unwrap_err();
    assert!(err.contains("守护进程未运行"), "缺守护进程要一句人话:{err}");
    std::fs::remove_dir_all(missing.parent().unwrap()).ok();
}
