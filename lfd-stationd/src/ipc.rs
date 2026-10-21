//! 守护进程 Unix socket 状态/命令接口(M4-3 工单 01)。
//!
//! 面板(CLI/Web)与 daemon 的本地协议:一行 JSON 请求、一行 JSON
//! 响应。socket 随守护进程生命周期起停;路径与仲裁锁同一风格
//! (docs/arbitration.md):`$XDG_RUNTIME_DIR/lfd-station.sock`,退到
//! `/tmp/lfd-station-<uid>.sock`。

use std::ffi::OsString;
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use lfd_station_protocol::led::{DEFAULT_BRIGHTNESS, DEFAULT_SPEED};

use crate::json::Json;
use crate::rumble::RUMBLE_PULSE;

/// socket 路径(读进程环境与真实 uid)。
pub fn socket_path() -> PathBuf {
    let uid = unsafe { libc::getuid() };
    socket_path_for(std::env::var_os("XDG_RUNTIME_DIR"), uid)
}

/// 路径解析本体(注入环境值,测试不碰进程环境)。
pub fn socket_path_for(xdg: Option<OsString>, uid: u32) -> PathBuf {
    match xdg {
        Some(dir) => PathBuf::from(dir).join("lfd-station.sock"),
        None => PathBuf::from(format!("/tmp/lfd-station-{uid}.sock")),
    }
}

/// 一行 JSON 请求解析出的命令。
#[derive(Debug, Clone, PartialEq)]
pub enum Request {
    /// 只读状态快照(v1)。
    Status,
    /// 设置灯效(构造规则与 CLI 共用,见 `led::build_led_request`)。
    Led {
        preset: String,
        colors: Vec<String>,
        speed: u8,
        brightness: u8,
        slot: u8,
    },
    /// 震动一发(默认脉宽与 CLI 的 `RUMBLE_PULSE` 同款)。
    Rumble {
        left: u8,
        right: u8,
        duration_ms: u64,
    },
    /// 强制刷新 info 缓存(236 应答)。
    Info,
}

impl Request {
    /// 解析一行 JSON 请求;形态不对、类型未知、数值越界都报人话错误。
    ///
    /// 这里只做"请求形状"校验;led 的预设/颜色数规则留给执行核
    /// (`build_led_request`),与 CLI 参数解析同一条错误文案路径。
    pub fn parse(line: &str) -> Result<Request, String> {
        let value = Json::parse(line).map_err(|e| format!("请求不是合法 JSON:{e}"))?;
        let kind = value
            .get("type")
            .and_then(Json::as_str)
            .ok_or("请求缺少字符串字段 type")?;
        match kind {
            "status" => Ok(Request::Status),
            "info" => Ok(Request::Info),
            "led" => Ok(Request::Led {
                preset: field_str(&value, "led", "preset")?,
                colors: match value.get("colors") {
                    None => Vec::new(),
                    Some(items) => items
                        .as_arr()
                        .ok_or("colors 必须是字符串数组")?
                        .iter()
                        .map(|c| {
                            c.as_str()
                                .map(str::to_string)
                                .ok_or("colors 必须是字符串数组")
                        })
                        .collect::<Result<Vec<_>, _>>()?,
                },
                speed: opt_u8(&value, "speed")?.unwrap_or(DEFAULT_SPEED),
                brightness: opt_u8(&value, "brightness")?.unwrap_or(DEFAULT_BRIGHTNESS),
                slot: opt_u8(&value, "slot")?.unwrap_or(0),
            }),
            "rumble" => Ok(Request::Rumble {
                left: field_u8(&value, "rumble", "left")?,
                right: field_u8(&value, "rumble", "right")?,
                duration_ms: match value.get("duration_ms") {
                    None => RUMBLE_PULSE.as_millis() as u64,
                    Some(v) => v
                        .as_int()
                        .filter(|n| *n >= 0)
                        .and_then(|n| u64::try_from(n).ok())
                        .ok_or("duration_ms 必须是非负整数(毫秒)")?,
                },
            }),
            other => Err(format!(
                "未知请求类型 {other:?}(可选 status/led/rumble/info)"
            )),
        }
    }
}

fn field_str(value: &Json, req: &str, field: &str) -> Result<String, String> {
    value
        .get(field)
        .and_then(Json::as_str)
        .map(str::to_string)
        .ok_or(format!("{req} 请求缺少字符串字段 {field}"))
}

fn field_u8(value: &Json, req: &str, field: &str) -> Result<u8, String> {
    opt_u8(value, field)?.ok_or(format!("{req} 请求缺少整数字段 {field}(0–255)"))
}

fn opt_u8(value: &Json, field: &str) -> Result<Option<u8>, String> {
    match value.get(field) {
        None => Ok(None),
        Some(v) => v
            .as_int()
            .and_then(|n| u8::try_from(n).ok())
            .map(Some)
            .ok_or(format!("{field} 必须是 0–255 的整数")),
    }
}

/// 一行 JSON 响应:`{"ok":true,"data":…}` 或 `{"ok":false,"error":"…"}`。
#[derive(Debug, Clone, PartialEq)]
pub enum Response {
    Ok(Json),
    Err(String),
}

impl Response {
    /// 渲染成单行 JSON(带换行,socket 协议一问一答的答半边)。
    pub fn to_line(&self) -> String {
        match self {
            Response::Ok(data) => Json::obj(vec![("ok", Json::Bool(true)), ("data", data.clone())]),
            Response::Err(message) => Json::obj(vec![
                ("ok", Json::Bool(false)),
                ("error", Json::str(message.clone())),
            ]),
        }
        .dump()
            + "\n"
    }
}

/// 请求的执行者(daemon 真实实现持设备句柄分时复用;测试注入假件)。
pub trait IpcHandler: Send + Sync {
    fn handle(&self, request: Request) -> Response;
}

/// 单个连接读一行的字节上限:请求都是一行小 JSON,超限按坏请求拒绝。
const REQUEST_LINE_LIMIT: usize = 64 * 1024;
/// 客户端连上不发数据的读期限:超时弃线,不占死单线程服务循环。
const CLIENT_READ_TIMEOUT: Duration = Duration::from_secs(5);
/// accept 轮询间隔(非阻塞 listener 的节拍,兼顾停机响应)。
const ACCEPT_POLL: Duration = Duration::from_millis(20);

/// 在 `path` 起 socket 服务,直到 `shutdown` 置位;返回前清理 socket 文件。
///
/// 单线程顺序处理(设备命令本来串行,面板与 CLI 足够);陈旧 socket
/// 文件(上次崩溃残留)先删除再绑定。停机旗标由调用方持有(主循环的
/// 信号路径),服务线程随守护进程生命周期存亡。
pub fn serve(
    path: &Path,
    handler: Arc<dyn IpcHandler>,
    shutdown: Arc<AtomicBool>,
) -> io::Result<()> {
    // 陈旧文件替换:flock 类自愈在这里不需要——文件本身就是残留物
    let _ = std::fs::remove_file(path);
    let listener = UnixListener::bind(path)?;
    listener.set_nonblocking(true)?;
    while !shutdown.load(Ordering::Relaxed) {
        match listener.accept() {
            Ok((stream, _)) => {
                // 单个连接的失败只影响该连接,不带走服务
                let _ = handle_connection(stream, &*handler);
            }
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(ACCEPT_POLL);
            }
            Err(_) => {
                // 罕见的其他 accept 错误:短暂退避后重试
                thread::sleep(ACCEPT_POLL);
            }
        }
    }
    drop(listener);
    let _ = std::fs::remove_file(path);
    Ok(())
}

/// 一条连接的一生:读一行请求 → 执行 → 写一行响应。
fn handle_connection(stream: UnixStream, handler: &dyn IpcHandler) -> io::Result<()> {
    stream.set_read_timeout(Some(CLIENT_READ_TIMEOUT))?;
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    let response = match read_limited_line(&mut reader, &mut line, REQUEST_LINE_LIMIT) {
        Ok(0) => Response::Err("请求为空(连接关闭)".to_string()),
        Ok(_) => match Request::parse(line.trim_end()) {
            Ok(request) => handler.handle(request),
            Err(message) => Response::Err(message),
        },
        Err(err) if err.kind() == io::ErrorKind::InvalidData => {
            Response::Err("请求行超长".to_string())
        }
        Err(err) => return Err(err),
    };
    // 响应总是写回(含坏请求的应答);只有连接本身坏了才放弃
    let mut stream = reader.into_inner();
    stream.write_all(response.to_line().as_bytes())?;
    stream.flush()
}

/// `read_line` 带长度上限:超限报 `InvalidData`,不无限缓冲。
///
/// 经 `fill_buf`/`consume` 手工搬字节,换行或 EOF 即一行的尽头
/// (请求是一行 UTF-8 JSON,超限的截断用 `from_utf8_lossy` 只影响报错)。
fn read_limited_line(
    reader: &mut BufReader<UnixStream>,
    line: &mut String,
    limit: usize,
) -> io::Result<usize> {
    loop {
        let (newline_at, available) = {
            let buf = reader.fill_buf()?;
            (buf.iter().position(|&b| b == b'\n'), buf.len())
        };
        let end = newline_at.map_or(available, |i| i + 1);
        let chunk = {
            let buf = reader.fill_buf()?;
            buf[..end].to_vec()
        };
        reader.consume(end);
        if line.len() + chunk.len() > limit {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "请求行超长"));
        }
        line.push_str(&String::from_utf8_lossy(&chunk));
        if newline_at.is_some() || end == 0 {
            return Ok(line.len());
        }
    }
}
