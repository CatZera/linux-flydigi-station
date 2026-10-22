//! 面板路由与代理(M4-3 工单 02)。
//!
//! `/api/*` 把请求透传给 daemon 的 Unix socket(一行 JSON 一问一答):
//! status 原样代理;led/rumble 在浏览器请求体上注入 `type` 后转发。
//! socket 客户端走 [`DaemonSocket`] trait——真实现是
//! `lfd-stationd::ipc::client_round_trip`,测试注入假件。守护进程不在
//! 时不是 HTTP 错误:轮询页拿到 200 + `ok:false` 人话,显示"等待守护
//! 进程"而不是报错刷屏(spec User Story 4/5)。

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Router, response::Html};
use serde_json::{Value, json};

use crate::page;

/// daemon socket 客户端接缝(真实现 [`UnixDaemonSocket`],测试注假件)。
pub trait DaemonSocket: Send + Sync {
    /// 发送一行 JSON 请求,取回一行 JSON 应答;连不上等故障回人话。
    fn round_trip(&self, request: &str) -> Result<String, String>;
}

/// 真实现:每问一答新开一条 Unix 连接(daemon 单线程顺序处理)。
pub struct UnixDaemonSocket {
    path: PathBuf,
}

impl UnixDaemonSocket {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }
}

impl DaemonSocket for UnixDaemonSocket {
    fn round_trip(&self, request: &str) -> Result<String, String> {
        lfd_stationd::ipc::client_round_trip(&self.path, request)
    }
}

/// 面板共享状态(axum state,Clone 即可分发给 handler)。
#[derive(Clone)]
pub struct PanelState {
    socket: Arc<dyn DaemonSocket>,
}

/// 组装全部路由(入口页 + /api 代理)。
pub fn router(socket: Arc<dyn DaemonSocket>) -> Router {
    Router::new()
        .route("/", get(index))
        .route("/api/status", get(api_status))
        .route("/api/lcd_status", get(api_lcd_status))
        .route("/api/led", post(api_command_led))
        .route("/api/rumble", post(api_command_rumble))
        .route("/api/sleep", post(api_command_sleep))
        .with_state(PanelState { socket })
}

/// 绑定并服务直到进程退出(main 的真入口;测试不真绑端口)。
pub async fn run(addr: SocketAddr, socket: Arc<dyn DaemonSocket>) -> std::io::Result<()> {
    let listener = tokio::net::TcpListener::bind(addr).await?;
    println!("面板已启动(只监听本机):http://{addr}/");
    axum::serve(listener, router(socket)).await
}

async fn index() -> Html<&'static str> {
    Html(page::INDEX_HTML)
}

async fn api_status(State(state): State<PanelState>) -> (StatusCode, Json<Value>) {
    let socket = state.socket;
    let (code, body) =
        tokio::task::spawn_blocking(move || proxy(&*socket, r#"{"type":"status"}"#.to_string()))
            .await
            .expect("代理线程不 panic");
    (code, Json(body))
}

/// LCD 上传进度快照:面板轮询的只读代理(帧 x/N、包 y/985 与终态)。
async fn api_lcd_status(State(state): State<PanelState>) -> (StatusCode, Json<Value>) {
    let socket = state.socket;
    let (code, body) = tokio::task::spawn_blocking(move || {
        proxy(&*socket, r#"{"type":"lcd_status"}"#.to_string())
    })
    .await
    .expect("代理线程不 panic");
    (code, Json(body))
}

async fn api_command_led(
    State(state): State<PanelState>,
    body: axum::body::Bytes,
) -> (StatusCode, Json<Value>) {
    let socket = state.socket;
    let (code, body) = tokio::task::spawn_blocking(move || forward_command(&*socket, "led", &body))
        .await
        .expect("代理线程不 panic");
    (code, Json(body))
}

async fn api_command_rumble(
    State(state): State<PanelState>,
    body: axum::body::Bytes,
) -> (StatusCode, Json<Value>) {
    let socket = state.socket;
    let (code, body) =
        tokio::task::spawn_blocking(move || forward_command(&*socket, "rumble", &body))
            .await
            .expect("代理线程不 panic");
    (code, Json(body))
}

/// 睡眠时间设置(面板屏幕设置卡;与 CLI `sleep` 同一设置,socket 消息
/// `sleep_set`,裁决见 docs/verified.md U6)。
async fn api_command_sleep(
    State(state): State<PanelState>,
    body: axum::body::Bytes,
) -> (StatusCode, Json<Value>) {
    let socket = state.socket;
    let (code, body) =
        tokio::task::spawn_blocking(move || forward_command(&*socket, "sleep_set", &body))
            .await
            .expect("代理线程不 panic");
    (code, Json(body))
}

/// 代理本体:发一行请求,把 daemon 的一行应答原样转成 HTTP JSON。
///
/// daemon 不在(socket 连不上)是页面的一种显示状态:200 + `ok:false`
/// 人话,浏览器轮询不摔 HTTP 错误。
fn proxy(socket: &dyn DaemonSocket, request: String) -> (StatusCode, Value) {
    match socket.round_trip(&request) {
        Ok(line) => match serde_json::from_str(&line) {
            Ok(value) => (StatusCode::OK, value),
            Err(err) => (
                StatusCode::OK,
                error_body(format!("守护进程应答不是合法 JSON:{err}")),
            ),
        },
        Err(message) => (StatusCode::OK, error_body(message)),
    }
}

/// 命令透传:浏览器请求体必须是 JSON 对象,注入 `type` 后交给代理。
fn forward_command(socket: &dyn DaemonSocket, kind: &str, body: &[u8]) -> (StatusCode, Value) {
    let mut value: Value = match serde_json::from_slice(body) {
        Ok(value) => value,
        Err(err) => {
            return (
                StatusCode::BAD_REQUEST,
                error_body(format!("请求体不是合法 JSON:{err}")),
            );
        }
    };
    let Value::Object(fields) = &mut value else {
        return (
            StatusCode::BAD_REQUEST,
            error_body("请求体必须是 JSON 对象(如 {\"preset\":\"on\"})".to_string()),
        );
    };
    fields.insert("type".to_string(), json!(kind));
    proxy(socket, value.to_string())
}

fn error_body(message: String) -> Value {
    json!({ "ok": false, "error": message })
}
