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

/// lcd_cancel(面板首测工单 03 W2):POST 无请求体,转发标准
/// lcd_cancel 请求,应答原样透传。
#[tokio::test]
async fn lcd_cancel_posts_the_cancel_request_verbatim() {
    let fake = FakeSocket::up(
        r#"{"ok":true,"data":{"message":"已请求取消:上传将中止并自动切回 DInput,用 lcd_status 轮询终态"}}"#,
    );
    let app = router(Arc::new(fake.clone()));

    let (status, body) = send(app, post_bytes("/api/lcd_cancel", b"")).await;

    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["ok"], serde_json::json!(true), "{body}");
    assert_eq!(
        fake.sent(),
        vec![r#"{"type":"lcd_cancel"}"#.to_string()],
        "面板只发标准 lcd_cancel 请求"
    );
}

/// 金样本:mode 查询应答(XInput 在位、可一键切回;工单 03 W3 状态卡
/// device_present=false 时的数据源)。
const MODE_XINPUT: &str = r#"{"ok":true,"data":{"mode":"xinput","reason":"xinput_mode","hint":"手柄在 XInput 模式(045e:028e,通用 Xbox 手柄,本套件功能不可用):可切回 DInput 恢复全功能","can_switch_back":true}}"#;

/// mode 查询(工单 03 W3):GET 转发标准 mode 请求,应答原样透传。
#[tokio::test]
async fn mode_get_proxies_the_query_verbatim() {
    let fake = FakeSocket::up(MODE_XINPUT);
    let app = router(Arc::new(fake.clone()));

    let (status, body) = send(app, get("/api/mode")).await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, serde_json::from_str::<Value>(MODE_XINPUT).unwrap());
    assert_eq!(
        fake.sent(),
        vec![r#"{"type":"mode"}"#.to_string()],
        "面板只发标准 mode 请求,不改写协议"
    );
}

/// 一键切回(工单 03 W3):POST 无请求体,转发标准 mode dinput 请求,
/// 应答原样透传(与 lcd_cancel 同款)。
#[tokio::test]
async fn mode_dinput_posts_the_switch_request_verbatim() {
    let fake = FakeSocket::up(
        r#"{"ok":true,"data":{"message":"已发送切换命令(A5 17):手柄将重枚举为本套件全功能形态(DInput 04b4:2412),守护进程会自动接管。"}}"#,
    );
    let app = router(Arc::new(fake.clone()));

    let (status, body) = send(app, post_bytes("/api/mode/dinput", b"")).await;

    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["ok"], serde_json::json!(true), "{body}");
    assert_eq!(
        fake.sent(),
        vec![r#"{"type":"mode","target":"dinput"}"#.to_string()],
        "面板只发标准 mode dinput 请求"
    );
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

// ---------------------------------------------------------------------------
// LCD 上传(M4-4 工单 04):浏览器把原图作为请求体 POST /api/lcd,后端
// 落临时文件、转 path 给 daemon lcd_upload、应答后清理。
// ---------------------------------------------------------------------------

/// 捕获型假 socket:round_trip 时按 lcd_upload 请求里的 path 读出临时
/// 文件内容并记下(此刻文件必然还在——删除发生在应答之后),应答可
/// 注入成功行/失败行。
struct CapturingSocket {
    requests: Arc<Mutex<Vec<String>>>,
    files: Arc<Mutex<Vec<Vec<u8>>>>,
    result: Result<String, String>,
}

impl DaemonSocket for CapturingSocket {
    fn round_trip(&self, request: &str) -> Result<String, String> {
        self.requests.lock().unwrap().push(request.to_string());
        let value: Value = serde_json::from_str(request).expect("lcd_upload 请求必须是 JSON");
        let path = value["path"].as_str().expect("lcd_upload 请求带 path");
        let bytes = std::fs::read(path).unwrap_or_else(|e| panic!("临时文件应可读({path}):{e}"));
        self.files.lock().unwrap().push(bytes);
        self.result.clone()
    }
}

fn post_bytes(uri: &str, body: &[u8]) -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri(uri)
        .header("content-type", "application/octet-stream")
        .body(Body::from(body.to_vec()))
        .unwrap()
}

/// 任意 PNG 头部形态的字节(web 层不做图像校验,daemon 侧 convert 才判)。
const PNG_BYTES: &[u8] = b"\x89PNG\r\n\x1a\n-fake-image-bytes-";

#[tokio::test]
async fn lcd_upload_lands_the_file_and_forwards_its_path() {
    let socket = CapturingSocket {
        requests: Arc::new(Mutex::new(Vec::new())),
        files: Arc::new(Mutex::new(Vec::new())),
        result: Ok(r#"{"ok":true,"data":{"message":"LCD 上传已开始"}}"#.to_string()),
    };
    let paths = Arc::clone(&socket.requests);
    let files = Arc::clone(&socket.files);
    let app = router(Arc::new(socket));

    let (status, body) = send(app, post_bytes("/api/lcd", PNG_BYTES)).await;

    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["ok"], serde_json::json!(true), "{body}");
    // daemon 收到的:类型 lcd_upload + 后端落盘的临时路径
    let captured: Value = {
        let all = paths.lock().unwrap().clone();
        assert_eq!(all.len(), 1, "恰好一条 lcd_upload 请求:{all:?}");
        serde_json::from_str(&all[0]).unwrap()
    };
    assert_eq!(captured["type"], serde_json::json!("lcd_upload"));
    assert!(
        !captured["path"].as_str().unwrap().is_empty(),
        "path 必须是非空字符串"
    );
    // 请求发出时刻,临时文件内容与上传字节逐字节一致
    let files = files.lock().unwrap().clone();
    assert_eq!(files, vec![PNG_BYTES.to_vec()], "上传字节原样落盘");
    // 应答之后临时文件必须被清理
    let path = captured["path"].as_str().unwrap();
    assert!(
        !std::path::Path::new(path).exists(),
        "临时文件 {path} 应已删除"
    );
}

#[tokio::test]
async fn lcd_upload_with_an_empty_body_gets_a_400_without_touching_the_socket() {
    let fake = FakeSocket::up("{}");
    let app = router(Arc::new(fake.clone()));

    let (status, body) = send(app, post_bytes("/api/lcd", b"")).await;

    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["ok"], serde_json::json!(false));
    let message = body["error"].as_str().unwrap();
    assert!(message.contains("文件"), "人话要点名文件:{message}");
    assert!(fake.sent().is_empty(), "空请求体不该发往 daemon");
}

#[tokio::test]
async fn lcd_upload_cleans_up_even_when_the_daemon_is_down() {
    let socket = CapturingSocket {
        requests: Arc::new(Mutex::new(Vec::new())),
        files: Arc::new(Mutex::new(Vec::new())),
        result: Err("守护进程未运行(等待守护进程:lfd-stationd 起来后自动恢复)".to_string()),
    };
    let paths = Arc::clone(&socket.requests);
    let app = router(Arc::new(socket));

    let (status, body) = send(app, post_bytes("/api/lcd", PNG_BYTES)).await;

    // 守护进程不在也是 200 + 人话(轮询页不刷 HTTP 错误,同 status 纪律)
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["ok"], serde_json::json!(false));
    assert!(body["error"].as_str().unwrap().contains("等待守护进程"));
    // daemon 没读成,文件照样要清干净(不留残留)
    let paths = paths.lock().unwrap().clone();
    assert_eq!(paths.len(), 1);
    let path = serde_json::from_str::<Value>(&paths[0]).unwrap();
    let path = path["path"].as_str().unwrap();
    assert!(
        !std::path::Path::new(path).exists(),
        "临时文件 {path} 应已删除"
    );
}

#[tokio::test]
async fn serves_embedded_apex4_studio_webp_asset() {
    let fake = FakeSocket::up("{}");
    let app = router(Arc::new(fake.clone()));

    let response = app
        .oneshot(get("/assets/apex4-studio.webp"))
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers().get("content-type").unwrap(),
        "image/webp"
    );
    assert_eq!(
        response.headers().get("cache-control").unwrap(),
        "public, max-age=3600"
    );
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    assert!(bytes.starts_with(b"RIFF"), "必须是合法 WebP 魔数");
    assert!(fake.sent().is_empty(), "静态资源不碰 daemon socket");
}

#[tokio::test]
async fn info_and_profiles_routes_proxy_to_daemon_ipc() {
    let fake = FakeSocket::up(r#"{"ok":true,"data":{"ok":1}}"#);
    let app = router(Arc::new(fake.clone()));

    let (status, body) = send(app.clone(), get("/api/info")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["ok"], serde_json::json!(true));

    let (status, body) = send(app.clone(), get("/api/profiles")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["ok"], serde_json::json!(true));

    let (status, body) = send(app.clone(), post_json("/api/profiles/use", r#"{"slot":1}"#)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["ok"], serde_json::json!(true));

    let (status, body) = send(
        app.clone(),
        post_json("/api/profiles/title", r#"{"slot":0,"title":"Apex"}"#),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["ok"], serde_json::json!(true));

    let (status, body) = send(app.clone(), post_json("/api/profiles/save", r#"{"slot":0}"#)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["ok"], serde_json::json!(true));

    let (status, body) = send(app, post_json("/api/profiles/reset", r#"{"slot":0}"#)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["ok"], serde_json::json!(true));

    let sent = fake.sent();
    assert_eq!(sent.len(), 6);
    assert_eq!(sent[0], r#"{"type":"info"}"#);
    assert_eq!(sent[1], r#"{"type":"config_list"}"#);
    let v2: Value = serde_json::from_str(&sent[2]).unwrap();
    assert_eq!(v2["type"], "config_use");
    assert_eq!(v2["slot"], 1);
    let v3: Value = serde_json::from_str(&sent[3]).unwrap();
    assert_eq!(v3["type"], "config_title");
    assert_eq!(v3["slot"], 0);
    assert_eq!(v3["title"], "Apex");
    let v4: Value = serde_json::from_str(&sent[4]).unwrap();
    assert_eq!(v4["type"], "config_save");
    assert_eq!(v4["slot"], 0);
    let v5: Value = serde_json::from_str(&sent[5]).unwrap();
    assert_eq!(v5["type"], "config_reset");
    assert_eq!(v5["slot"], 0);
}

#[tokio::test]
async fn m2_config_routes_proxy_commands_and_validate_inputs() {
    let fake = FakeSocket::up(r#"{"ok":true,"data":{"ok":1}}"#);
    let app = router(Arc::new(fake.clone()));

    // GET /api/config default slot=0 & explicit slot=3
    let (status, _) = send(app.clone(), get("/api/config")).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = send(app.clone(), get("/api/config?slot=3")).await;
    assert_eq!(status, StatusCode::OK);

    // Invalid slot query rejected with 400
    let (status, body) = send(app.clone(), get("/api/config?slot=8")).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["ok"], serde_json::json!(false));

    // POST /api/keymap, /api/forceadapt, /api/macros, /api/macros/delete
    let (status, _) = send(
        app.clone(),
        post_json("/api/keymap", r#"{"slot":0,"key":"M1","target":"A"}"#),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, _) = send(
        app.clone(),
        post_json(
            "/api/forceadapt",
            r#"{"slot":0,"side":"L","mode":"lock","pos":100}"#,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, _) = send(
        app.clone(),
        post_json(
            "/api/macros",
            r#"{"slot":0,"bind_key":"M1","enable":"press","actions":[{"delay_ms":0,"key":"A","event":"press"}]}"#,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, _) = send(
        app.clone(),
        post_json("/api/macros/delete", r#"{"slot":0,"bind_key":"M1"}"#),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let sent = fake.sent();
    assert_eq!(sent.len(), 6);
    assert_eq!(serde_json::from_str::<Value>(&sent[0]).unwrap()["type"], "config_read");
    assert_eq!(serde_json::from_str::<Value>(&sent[0]).unwrap()["slot"], 0);
    assert_eq!(serde_json::from_str::<Value>(&sent[1]).unwrap()["slot"], 3);
    assert_eq!(serde_json::from_str::<Value>(&sent[2]).unwrap()["type"], "keymap_set");
    assert_eq!(
        serde_json::from_str::<Value>(&sent[3]).unwrap()["type"],
        "force_adapt_set"
    );
    assert_eq!(serde_json::from_str::<Value>(&sent[4]).unwrap()["type"], "macro_write");
    assert_eq!(
        serde_json::from_str::<Value>(&sent[5]).unwrap()["type"],
        "macro_delete"
    );
}

#[tokio::test]
async fn profiles_export_returns_binary_or_json_error_and_import_validates_body() {
    // 1) Binary export success
    let fake_ok = FakeSocket::up(r#"{"ok":true,"data":{"slot":2,"layout":"v3.0","len":4,"blob_hex":"00034c20"}}"#);
    let app_ok = router(Arc::new(fake_ok.clone()));
    let response = app_ok
        .oneshot(get("/api/profiles/export?slot=2"))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers().get("content-type").unwrap(),
        "application/octet-stream"
    );
    assert_eq!(
        response.headers().get("content-disposition").unwrap(),
        "attachment; filename=\"apex4-slot-2.fdgprofile\""
    );
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    assert_eq!(&bytes[..], &[0x00, 0x03, 0x4c, 0x20]);

    // 2) Export when daemon offline returns 200 JSON ok:false
    let fake_down = FakeSocket::down("守护进程未运行");
    let app_down = router(Arc::new(fake_down));
    let (status, body) = send(app_down, get("/api/profiles/export?slot=0")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["ok"], serde_json::json!(false));

    // 3) Import binary & empty/oversized body rejection
    let fake_imp = FakeSocket::up(r#"{"ok":true,"data":{"message":"ok"}}"#);
    let app_imp = router(Arc::new(fake_imp.clone()));

    let (status, body) = send(
        app_imp.clone(),
        Request::builder()
            .method("POST")
            .uri("/api/profiles/import?slot=1")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["ok"], serde_json::json!(false));

    let (status, body) = send(
        app_imp.clone(),
        Request::builder()
            .method("POST")
            .uri("/api/profiles/import?slot=1")
            .body(Body::from(vec![0u8; 4097]))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["ok"], serde_json::json!(false));

    let (status, body) = send(
        app_imp,
        Request::builder()
            .method("POST")
            .uri("/api/profiles/import?slot=1")
            .body(Body::from(vec![0x00u8, 0x03, 0x4c, 0x20]))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["ok"], serde_json::json!(true));
    let sent = fake_imp.sent();
    assert_eq!(sent.len(), 1);
    let req: Value = serde_json::from_str(&sent[0]).unwrap();
    assert_eq!(req["type"], "config_import");
    assert_eq!(req["slot"], 1);
    assert_eq!(req["blob_hex"], "00034c20");
}

#[tokio::test]
async fn m3_routes_proxy_to_daemon_ipc() {
    let fake = FakeSocket::up(r#"{"ok":true,"data":{"ok":1}}"#);
    let app = router(Arc::new(fake.clone()));

    let (status, _) = send(app.clone(), get("/api/input")).await;
    assert_eq!(status, StatusCode::OK);

    let (status, _) = send(app.clone(), get("/api/modules")).await;
    assert_eq!(status, StatusCode::OK);

    let (status, _) = send(
        app.clone(),
        post_json(
            "/api/stick",
            r#"{"slot":0,"side":"L","curve":"default","dead_zone":5,"edge":120,"p1x":30,"p1y":30,"p2x":90,"p2y":90}"#,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, _) = send(
        app.clone(),
        post_json(
            "/api/motion",
            r#"{"slot":0,"map_type":"right_stick","enable_key1":12,"enable_key2":0,"enable_type":"press","dead_zone":4,"sensitivity":30,"use_mode":"fps"}"#,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, _) = send(
        app.clone(),
        post_json(
            "/api/vibration",
            r#"{"slot":0,"enabled":true,"left_scale":80,"right_scale":60}"#,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, _) = send(
        app,
        post_json("/api/calibrate", r#"{"open":true}"#),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let sent = fake.sent();
    assert_eq!(sent.len(), 6);
    assert_eq!(
        serde_json::from_str::<Value>(&sent[0]).unwrap()["type"],
        "live_input"
    );
    assert_eq!(
        serde_json::from_str::<Value>(&sent[1]).unwrap()["type"],
        "module_versions"
    );
    assert_eq!(
        serde_json::from_str::<Value>(&sent[2]).unwrap()["type"],
        "stick_set"
    );
    assert_eq!(
        serde_json::from_str::<Value>(&sent[3]).unwrap()["type"],
        "motion_set"
    );
    assert_eq!(
        serde_json::from_str::<Value>(&sent[4]).unwrap()["type"],
        "vibration_set"
    );
    assert_eq!(
        serde_json::from_str::<Value>(&sent[5]).unwrap()["type"],
        "adc_calibrate"
    );
}
