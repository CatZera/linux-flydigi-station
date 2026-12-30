//! `lfd-stationctl status` 接缝(M4-3 工单 02):读 daemon socket 的一行
//! 终端版。
//!
//! 起真 socket 服务注入假应答(金样本 status 快照),CLI 侧走完整的
//! client → 一行渲染;守护进程不在时一句人话退出。不碰硬件。

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use lfd_stationctl::status::status_line;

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

/// 起假 Unix socket 服务并等就绪,返回(停机句柄、停机旗标、socket 路径)。
fn spawn_raw_server(reply_line: String) -> (thread::JoinHandle<()>, Arc<AtomicBool>, PathBuf) {
    let shutdown = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&shutdown);
    let dir = scratch_dir("serve");
    let path = dir.join("s.sock");
    let listener = UnixListener::bind(&path).expect("socket 服务必须可绑定");
    listener.set_nonblocking(true).unwrap();
    let handle = thread::spawn(move || {
        while !flag.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((stream, _)) => {
                    let mut reader = BufReader::new(stream);
                    let mut req = String::new();
                    let _ = reader.read_line(&mut req);
                    let mut stream = reader.into_inner();
                    let _ = stream.write_all(reply_line.as_bytes());
                    let _ = stream.write_all(b"\n");
                    let _ = stream.flush();
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(10));
                }
                Err(_) => break,
            }
        }
    });
    (handle, shutdown, path)
}

fn spawn_status_server(data: &str) -> (thread::JoinHandle<()>, Arc<AtomicBool>, PathBuf) {
    spawn_raw_server(format!("{{\"ok\":true,\"data\":{data}}}"))
}

fn spawn_error_server(error: &str) -> (thread::JoinHandle<()>, Arc<AtomicBool>, PathBuf) {
    spawn_raw_server(format!("{{\"ok\":false,\"error\":\"{error}\"}}"))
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
    let line = status_line(&path).expect("在位快照可渲染");
    stop(handle, shutdown, path);

    assert!(line.contains("在位"), "{line}");
    assert!(line.contains("有线"), "{line}");
    assert!(line.contains("4/5"), "{line}");
    assert!(line.contains("6.8.3.5"), "{line}");
    assert!(line.contains("512 Hz"), "{line}");
    assert!(line.contains("推流中"), "{line}");
}

#[test]
fn renders_charging_sentinel_six_in_plain_chinese() {
    let charging = PRESENT.replace("\"battery_level\":4", "\"battery_level\":6");
    let (handle, shutdown, path) = spawn_status_server(&charging);
    let line = status_line(&path).expect("充电快照可渲染");
    stop(handle, shutdown, path);

    assert!(line.contains("充电中"), "哨兵 6 必须转成充电中:{line}");
}

#[test]
fn renders_absent_device_as_waiting_message() {
    let (handle, shutdown, path) = spawn_status_server(ABSENT);
    let line = status_line(&path).expect("无设备快照可渲染");
    stop(handle, shutdown, path);

    assert!(line.contains("等待设备"), "{line}");
}

#[test]
fn surfaces_daemon_absent_and_daemon_error_in_plain_chinese() {
    let missing = scratch_dir("absent").join("nope.sock");
    let err = status_line(&missing).unwrap_err();
    assert!(err.contains("等待守护进程"), "{err}");
    std::fs::remove_dir_all(missing.parent().unwrap()).ok();

    let (handle, shutdown, path) = spawn_error_server("内部故障");
    let err = status_line(&path).unwrap_err();
    stop(handle, shutdown, path);
    assert!(err.contains("内部故障"), "{err}");
}
