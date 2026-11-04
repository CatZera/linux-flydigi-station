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
        .route("/api/lcd_cancel", post(api_lcd_cancel))
        .route("/api/mode", get(api_mode_query))
        .route("/api/mode/dinput", post(api_mode_dinput))
        .route("/api/led", post(api_command_led))
        .route("/api/rumble", post(api_command_rumble))
        .route("/api/sleep", post(api_command_sleep))
        .route("/api/lcd", post(api_lcd_upload))
        .layer(axum::extract::DefaultBodyLimit::max(LCD_UPLOAD_BODY_LIMIT))
        .with_state(PanelState { socket })
}

/// LCD 上传请求体上限:单帧 PNG/35 帧 GIF 远小于此;只防异常大请求
/// 占内存(axum 默认 2 MiB 对"大图先上传后缩放"的场景偏小)。
const LCD_UPLOAD_BODY_LIMIT: usize = 32 * 1024 * 1024;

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

/// 请求取消进行中的 LCD 上传(面板首测工单 03 W2):无请求体,转发
/// 标准 lcd_cancel 请求,应答原样透传。
async fn api_lcd_cancel(State(state): State<PanelState>) -> (StatusCode, Json<Value>) {
    let socket = state.socket;
    let (code, body) = tokio::task::spawn_blocking(move || {
        proxy(&*socket, r#"{"type":"lcd_cancel"}"#.to_string())
    })
    .await
    .expect("代理线程不 panic");
    (code, Json(body))
}

/// USB 模式查询(工单 03 W3):状态卡在 device_present=false 时的
/// "为什么不在位"数据源(三态 + 原因 + 一键切回可用性),标准 mode
/// 请求原样代理。
async fn api_mode_query(State(state): State<PanelState>) -> (StatusCode, Json<Value>) {
    let socket = state.socket;
    let (code, body) =
        tokio::task::spawn_blocking(move || proxy(&*socket, r#"{"type":"mode"}"#.to_string()))
            .await
            .expect("代理线程不 panic");
    (code, Json(body))
}

/// 一键切回 DInput(工单 03 W3):无请求体,转发标准 mode dinput 请求,
/// 应答原样透传(与 lcd_cancel 同款)。
async fn api_mode_dinput(State(state): State<PanelState>) -> (StatusCode, Json<Value>) {
    let socket = state.socket;
    let (code, body) = tokio::task::spawn_blocking(move || {
        proxy(&*socket, r#"{"type":"mode","target":"dinput"}"#.to_string())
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

/// LCD 壁纸/动画上传:浏览器把原图(PNG/GIF 等)作为请求体原生上传,
/// 后端落到临时文件、把路径转给 daemon 的 `lcd_upload`。daemon 在应答
/// 前已同步读完文件(读失败也回一行错误),round trip 返回后无论成败
/// 都删除临时文件。
async fn api_lcd_upload(
    State(state): State<PanelState>,
    body: axum::body::Bytes,
) -> (StatusCode, Json<Value>) {
    if body.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(error_body(
                "上传文件为空(先选择一张 PNG 或 GIF)".to_string(),
            )),
        );
    }
    let socket = state.socket;
    let (code, body) = tokio::task::spawn_blocking(move || lcd_upload_via_socket(&*socket, &body))
        .await
        .expect("代理线程不 panic");
    (code, Json(body))
}

/// 上传代理本体:临时文件 → `{"type":"lcd_upload","path":…}` → 删文件。
fn lcd_upload_via_socket(socket: &dyn DaemonSocket, bytes: &[u8]) -> (StatusCode, Value) {
    let path = match write_temp_upload(bytes) {
        Ok(path) => path,
        Err(err) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                error_body(format!("保存上传文件失败:{err}")),
            );
        }
    };
    let request = json!({
        "type": "lcd_upload",
        "path": path.display().to_string(),
    })
    .to_string();
    let result = proxy(socket, request);
    // 删除失败不报错:残留文件无害(唯一名,不堵后续上传)
    let _ = std::fs::remove_file(&path);
    result
}

/// 把上传字节落到系统临时目录的唯一路径(进程号 + 计数器,不引
/// tempfile 依赖;扩展名省略——daemon 侧格式嗅探不靠扩展名)。
fn write_temp_upload(bytes: &[u8]) -> std::io::Result<std::path::PathBuf> {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let path = std::env::temp_dir().join(format!(
        "lfd-station-web-lcd-{}-{}.upload",
        std::process::id(),
        COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    std::fs::write(&path, bytes)?;
    Ok(path)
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
