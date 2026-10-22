//! /api 接缝(M4-3 工单 02):面板路由对着假 daemon socket 跑。
//!
//! socket 客户端走 `DaemonSocket` trait 注入(真实现是 Unix socket
//! 一问一答,见 lfd-stationd::ipc::client_round_trip):status 两态
//! (设备在位/无设备)原样透传、命令注入 type 后透传、守护进程不在回
//! 人话、浏览器请求体坏 JSON 回 400。全部 tower oneshot,不真绑端口。

use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use serde_json::Value;
use tower::ServiceExt;

use lfd_station_web::server::{DaemonSocket, router};

/// 假 socket:记下每条请求;应答固定(up = 一行应答,down = 连不上)。
#[derive(Clone)]
struct FakeSocket {
    requests: Arc<Mutex<Vec<String>>>,
    result: Arc<Result<String, String>>,
}

impl FakeSocket {
    fn up(line: &str) -> Self {
        Self {
            requests: Arc::new(Mutex::new(Vec::new())),
            result: Arc::new(Ok(line.to_string())),
        }
    }

    fn down(message: &str) -> Self {
        Self {
            requests: Arc::new(Mutex::new(Vec::new())),
            result: Arc::new(Err(message.to_string())),
        }
    }

    fn sent(&self) -> Vec<String> {
        self.requests.lock().unwrap().clone()
    }
}

impl DaemonSocket for FakeSocket {
    fn round_trip(&self, request: &str) -> Result<String, String> {
        self.requests.lock().unwrap().push(request.to_string());
        (*self.result).clone()
    }
}

/// 一发一收:取状态码与 JSON 应答体。
async fn send(app: Router, request: Request<Body>) -> (StatusCode, Value) {
    let response = app.oneshot(request).await.expect("oneshot 不失败");
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("应答体可读");
    let value = serde_json::from_slice(&bytes).expect("应答体是 JSON");
    (status, value)
}

fn get(uri: &str) -> Request<Body> {
    Request::builder().uri(uri).body(Body::empty()).unwrap()
}

fn post_json(uri: &str, body: &str) -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri(uri)
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

/// 金样本:设备在位的 status 应答(status_v1 全字段)。
const STATUS_PRESENT: &str = r#"{"ok":true,"data":{"schema":1,"version":"0.1.0","device_present":true,"connection":1,"battery_level":4,"battery_charging":false,"firmware":"6.8.3.5","cpu_type":1,"relay_hz":512,"imu_streaming":true}}"#;

/// 金样本:无设备的 status 应答(设备派生字段 null 恒在)。
const STATUS_ABSENT: &str = r#"{"ok":true,"data":{"schema":1,"version":"0.1.0","device_present":false,"connection":null,"battery_level":null,"battery_charging":null,"firmware":null,"cpu_type":null,"relay_hz":0,"imu_streaming":false}}"#;

#[tokio::test]
async fn status_proxies_the_present_snapshot_verbatim() {
    let fake = FakeSocket::up(STATUS_PRESENT);
    let app = router(Arc::new(fake.clone()));

    let (status, body) = send(app, get("/api/status")).await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, serde_json::from_str::<Value>(STATUS_PRESENT).unwrap());
    // 面板只发标准 status 请求,不改写协议
    assert_eq!(fake.sent(), vec![r#"{"type":"status"}"#.to_string()]);
}

#[tokio::test]
async fn status_proxies_the_absent_snapshot_verbatim() {
    let fake = FakeSocket::up(STATUS_ABSENT);
    let app = router(Arc::new(fake.clone()));

    let (status, body) = send(app, get("/api/status")).await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["ok"], serde_json::json!(true));
    assert_eq!(body["data"]["device_present"], serde_json::json!(false));
    // null 键恒在(协议 v1 字段只增不删),页面据此显示"等待设备"
    assert!(body["data"]["battery_level"].is_null());
}

#[tokio::test]
async fn daemon_down_is_a_plain_state_not_an_http_error() {
    let fake = FakeSocket::down("守护进程未运行(等待守护进程:lfd-stationd 起来后自动恢复)");
    let app = router(Arc::new(fake));

    let (status, body) = send(app, get("/api/status")).await;

    // 轮询页不刷 HTTP 错误:守护进程不在也是 200 + 人话,页面显示"等待守护进程"
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["ok"], serde_json::json!(false));
    let message = body["error"].as_str().unwrap();
    assert!(message.contains("等待守护进程"), "给页面的人话:{message}");
}

#[tokio::test]
async fn led_posts_forward_the_body_with_type_injected() {
    let fake = FakeSocket::up(r#"{"ok":true,"data":{"message":"LED 已写入"}}"#);
    let app = router(Arc::new(fake.clone()));

    let (status, body) = send(
        app,
        post_json(
            "/api/led",
            r#"{"preset":"rainbow","speed":40,"brightness":60}"#,
        ),
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["ok"], serde_json::json!(true));
    // 发给 daemon 的一行:浏览器字段原样 + 注入 type
    assert_eq!(fake.sent().len(), 1);
    let forwarded: Value = serde_json::from_str(&fake.sent()[0]).unwrap();
    assert_eq!(forwarded["type"], serde_json::json!("led"));
    assert_eq!(forwarded["preset"], serde_json::json!("rainbow"));
    assert_eq!(forwarded["speed"], serde_json::json!(40));
    assert_eq!(forwarded["brightness"], serde_json::json!(60));
}

#[tokio::test]
async fn rumble_posts_forward_the_body_with_type_injected() {
    let fake = FakeSocket::up(r#"{"ok":true,"data":{"message":"已震动"}}"#);
    let app = router(Arc::new(fake.clone()));

    let (status, body) = send(
        app,
        post_json(
            "/api/rumble",
            r#"{"left":180,"right":120,"duration_ms":300}"#,
        ),
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["ok"], serde_json::json!(true));
    let forwarded: Value = serde_json::from_str(&fake.sent()[0]).unwrap();
    assert_eq!(forwarded["type"], serde_json::json!("rumble"));
    assert_eq!(forwarded["left"], serde_json::json!(180));
    assert_eq!(forwarded["right"], serde_json::json!(120));
    assert_eq!(forwarded["duration_ms"], serde_json::json!(300));
}

#[tokio::test]
async fn sleep_posts_forward_the_body_with_type_injected() {
    // 屏幕设置卡的睡眠控制:与 CLI sleep 同一设置(U6 裁决),socket
    // 消息名 sleep_set
    let fake = FakeSocket::up(r#"{"ok":true,"data":{"message":"已设置自动睡眠时间:15 分钟"}}"#);
    let app = router(Arc::new(fake.clone()));

    let (status, body) = send(app, post_json("/api/sleep", r#"{"minutes":15}"#)).await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["ok"], serde_json::json!(true));
    let forwarded: Value = serde_json::from_str(&fake.sent()[0]).unwrap();
    assert_eq!(forwarded["type"], serde_json::json!("sleep_set"));
    assert_eq!(forwarded["minutes"], serde_json::json!(15));
}

/// 金样本:上传中的 lcd_status 应答(帧 x/N、包 y/985 与终态错误字段)。
const LCD_STATUS_MID: &str = r#"{"ok":true,"data":{"active":true,"state":"uploading","frame":2,"frames_total":35,"packet":100,"packets_total":985,"error":null}}"#;

#[tokio::test]
async fn lcd_status_proxies_the_snapshot_verbatim() {
    let fake = FakeSocket::up(LCD_STATUS_MID);
    let app = router(Arc::new(fake.clone()));

    let (status, body) = send(app, get("/api/lcd_status")).await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, serde_json::from_str::<Value>(LCD_STATUS_MID).unwrap());
    // 面板只发标准 lcd_status 请求,不改写协议
    assert_eq!(fake.sent(), vec![r#"{"type":"lcd_status"}"#.to_string()]);
}

#[tokio::test]
async fn command_errors_from_the_daemon_are_forwarded_as_is() {
    // 手柄不在位:daemon 回 ok:false 人话;面板 200 原样转给页面显示"等待设备"
    let fake = FakeSocket::up(r#"{"ok":false,"error":"手柄不在位(等待设备:插上后自动恢复)"}"#);
    let app = router(Arc::new(fake));

    let (status, body) = send(app, post_json("/api/led", r#"{"preset":"on"}"#)).await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["ok"], serde_json::json!(false));
    assert_eq!(
        body["error"].as_str().unwrap(),
        "手柄不在位(等待设备:插上后自动恢复)"
    );
}

#[tokio::test]
async fn command_posts_with_a_broken_body_get_a_400() {
    let fake = FakeSocket::up("{}");
    let app = router(Arc::new(fake.clone()));

    // 不是 JSON / 不是对象,都不该去打扰 daemon
    for bad in ["preset", "[1,2]", "\"on\"", "3"] {
        let (status, body) = send(app.clone(), post_json("/api/led", bad)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "请求体 {bad:?}");
        assert_eq!(body["ok"], serde_json::json!(false));
        assert!(body["error"].as_str().unwrap().contains("JSON"));
    }
    assert!(fake.sent().is_empty(), "坏请求体不该发往 daemon");
}
