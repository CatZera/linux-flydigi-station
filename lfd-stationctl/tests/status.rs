//! `lfd-stationctl status` 接缝(M4-3 工单 02):读 daemon socket 的一行
//! 终端版。
//!
//! 起真 socket 服务注入假处理器(金样本 status 快照),CLI 侧走完整的
//! client → 一行渲染;守护进程不在时一句人话退出。不碰硬件。

use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use lfd_stationctl::status::status_line;
use lfd_stationd::ipc::{IpcHandler, Request, Response, serve};
use lfd_stationd::json::Json;

/// 假处理器:status 回构造时给的应答(ok 负载或错误),其余报错。
struct FixedStatus(Response);

impl IpcHandler for FixedStatus {
    fn handle(&self, request: Request) -> Response {
        match request {
            Request::Status => self.0.clone(),
            other => Response::Err(format!("假件不执行 {other:?}")),
        }
    }
}

fn scratch_dir(tag: &str) -> PathBuf {
    static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "lfd-ctl-status-test-{}-{tag}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// 起假服务并等就绪,返回(停机句柄、socket 路径)。
fn spawn_status_server(data: &str) -> (thread::JoinHandle<()>, Arc<AtomicBool>, PathBuf) {
    let payload = Json::parse(data).expect("金样本必须是合法 JSON");
    spawn_response_server(Response::Ok(payload))
}

/// 同上,但直接给完整应答(测 ok:false 路径)。
fn spawn_response_server(response: Response) -> (thread::JoinHandle<()>, Arc<AtomicBool>, PathBuf) {
    let shutdown = Arc::new(AtomicBool::new(false));
    let handler: Arc<dyn IpcHandler> = Arc::new(FixedStatus(response));
    let flag = Arc::clone(&shutdown);
    let dir = scratch_dir("serve");
    let path = dir.join("s.sock");
    let serve_path = path.clone();
    let handle = thread::spawn(move || {
        serve(&serve_path, handler, flag).expect("socket 服务必须可启动");
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    while UnixStream::connect(&path).is_err() {
        assert!(Instant::now() < deadline, "socket 服务 5s 内未就绪");
        thread::sleep(Duration::from_millis(10));
    }
    (handle, shutdown, path)
}

fn stop(handle: thread::JoinHandle<()>, shutdown: Arc<AtomicBool>, path: PathBuf) {
    shutdown.store(true, Ordering::Relaxed);
    handle.join().expect("服务器线程干净退出");
    std::fs::remove_dir_all(path.parent().unwrap()).ok();
}

/// 金样本:设备在位的 v1 快照(status.rs 两态金样本同源)。
const PRESENT: &str = r#"{"schema":1,"version":"0.1.0","device_present":true,"connection":1,"battery_level":4,"battery_charging":false,"firmware":"6.8.3.5","cpu_type":1,"relay_hz":512,"imu_streaming":true}"#;

/// 金样本:无设备的 v1 快照(null 键恒在)。
const ABSENT: &str = r#"{"schema":1,"version":"0.1.0","device_present":false,"connection":null,"battery_level":null,"battery_charging":null,"firmware":null,"cpu_type":null,"relay_hz":0,"imu_streaming":false}"#;

#[test]
fn renders_the_present_snapshot_as_one_line() {
    let (handle, shutdown, path) = spawn_status_server(PRESENT);
    let line = status_line(&path).expect("在位快照渲染成功");
    assert_eq!(
        line,
        "在位 | 连接:有线 | 电量:4/5 | 固件:6.8.3.5 | 报文率:512 Hz | IMU:推流中"
    );
    stop(handle, shutdown, path);
}

#[test]
fn renders_the_absent_snapshot_as_a_waiting_line() {
    let (handle, shutdown, path) = spawn_status_server(ABSENT);
    let line = status_line(&path).expect("无设备也是有效状态");
    assert_eq!(line, "手柄不在位(等待设备:插上后自动恢复)");
    stop(handle, shutdown, path);
}

#[test]
fn maps_the_charging_sentinel_and_dock_connection_to_plain_words() {
    // 电量 6 = 充电哨兵;连接 0 = 底座
    let charging = PRESENT
        .replace(r#""battery_level":4"#, r#""battery_level":6"#)
        .replace(r#""battery_charging":false"#, r#""battery_charging":true"#)
        .replace(r#""connection":1"#, r#""connection":0"#)
        .replace(r#""imu_streaming":true"#, r#""imu_streaming":false"#);
    let (handle, shutdown, path) = spawn_status_server(&charging);
    let line = status_line(&path).expect("快照渲染成功");
    assert_eq!(
        line,
        "在位 | 连接:底座 | 电量:充电中 | 固件:6.8.3.5 | 报文率:512 Hz | IMU:停"
    );
    stop(handle, shutdown, path);
}

#[test]
fn daemon_down_is_one_plain_line() {
    let missing = scratch_dir("absent").join("nope.sock");
    let err = status_line(&missing).unwrap_err();
    assert!(err.contains("守护进程未运行"), "人话一行:{err}");
    std::fs::remove_dir_all(missing.parent().unwrap()).ok();
}

#[test]
fn daemon_error_responses_are_reported_not_panicked() {
    // ok:false 的应答(如执行面故障)→ 一行人话,不堆栈
    let (handle, shutdown, path) =
        spawn_response_server(Response::Err("设备信息查询失败:超时".into()));
    let err = status_line(&path).unwrap_err();
    assert!(err.contains("状态不可用"), "{err}");
    assert!(err.contains("设备信息查询失败"), "{err}");
    stop(handle, shutdown, path);
}
