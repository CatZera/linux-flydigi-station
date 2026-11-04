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
    /// 设置自动睡眠时间(面板屏幕设置卡的落点;与 CLI `sleep` 同一对
    /// 字节 `05 F2 02 <t>`——文档把这对字节同时标为"手柄睡眠/屏幕
    /// 睡眠",按同一设置处理,不另设第二条命令,裁决见
    /// docs/verified.md U6)。
    SleepSet {
        /// 分钟(0–255)。
        minutes: u8,
    },
    /// 启动 LCD 上传(读文件+转换在 socket 线程同步完成,上传本体在
    /// 后台线程;进度经 [`Request::LcdStatus`] 轮询)。
    LcdUpload {
        /// 图像文件路径(PNG/静态图/GIF)。
        path: String,
    },
    /// 查询 LCD 上传进度(帧 x/N、包 y/985 与终态错误)。
    LcdStatus,
    /// 请求取消进行中的 LCD 上传(工单 03 W2:卡死可取消;上传线程在
    /// 应答等待的检查点中止并走既有退回/needs_replug 语义)。
    LcdCancel,
    /// 查询 USB 模式三态与"为什么不在位"的原因(工单 03 W3:面板状态卡
    /// 在 device_present=false 时的数据源)。
    ModeQuery,
    /// 切回 DInput(工单 03 W3 一键切回:XInput 在位时经 usbfs 发
    /// `A5 17`;机器与 CLI `mode dinput` 共用,见 `lfd_stationd::mode`)。
    ModeDinput,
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
            "sleep_set" => Ok(Request::SleepSet {
                minutes: field_u8(&value, "sleep_set", "minutes")?,
            }),
            "lcd_status" => Ok(Request::LcdStatus),
            "lcd_cancel" => Ok(Request::LcdCancel),
            "mode" => match value.get("target").and_then(Json::as_str) {
                None => Ok(Request::ModeQuery),
                Some("dinput") => Ok(Request::ModeDinput),
                // 切走是 CLI 场景:daemon 常驻手柄旁,面板只需要查询与切回
                Some("xinput") => Err("mode xinput 不走守护进程:守护进程常驻手柄旁、不提供切走;\
                     要变成任何机器都认识的 Xbox 手柄,请用 lfd-stationctl mode xinput"
                    .to_string()),
                Some(other) => Err(format!(
                    "mode 的 target 只认 dinput(切回)或省略(查询),实际 {other:?}"
                )),
            },
            "lcd_upload" => Ok(Request::LcdUpload {
                path: field_str(&value, "lcd_upload", "path")?,
            }),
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
                "未知请求类型 {other:?}\
                 (可选 status/led/rumble/info/sleep_set/lcd_upload/lcd_status/lcd_cancel/mode)"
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

// ---------------------------------------------------------------------------
// 客户端(CLI status 与 Web 面板共用,M4-3 工单 02)
// ---------------------------------------------------------------------------

/// 客户端一次请求的整体期限:daemon 侧命令最坏是"设备事务 + 中继让路",
/// 秒级;给到 10s 只作防线,不参与正常时序。
const CLIENT_TOTAL_TIMEOUT: Duration = Duration::from_secs(10);

/// 一问一答客户端:连上 `path`、写一行请求、读一行响应。
///
/// 每次调用新开一条连接(daemon 单线程顺序处理连接,常驻连接只会
/// 占死服务循环)。守护进程不在时回一句人话,不把 io 错误码甩给用户;
/// `Ok` 只代表"拿到了一行应答",`ok:false` 的业务错误由调用方解读。
pub fn client_round_trip(path: &Path, request: &str) -> Result<String, String> {
    let connect = || -> io::Result<UnixStream> {
        let stream = UnixStream::connect(path)?;
        stream.set_read_timeout(Some(CLIENT_TOTAL_TIMEOUT))?;
        stream.set_write_timeout(Some(CLIENT_TOTAL_TIMEOUT))?;
        Ok(stream)
    };
    let mut stream = connect().map_err(|err| daemon_absent_or_failed(path, &err))?;
    stream
        .write_all(request.as_bytes())
        .and_then(|()| stream.write_all(b"\n"))
        .map_err(|err| format!("socket 写失败:{err}"))?;
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader
        .read_line(&mut line)
        .map_err(|err| format!("socket 读失败:{err}"))?;
    if line.trim().is_empty() {
        return Err(format!("守护进程应答为空(连接被关闭):{}", path.display()));
    }
    Ok(line.trim_end().to_string())
}

/// 连接失败 → 人话:路径还不存在/拒绝连接 = 守护进程未运行;其余带原错误。
fn daemon_absent_or_failed(path: &Path, err: &io::Error) -> String {
    match err.kind() {
        io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused => format!(
            "守护进程未运行(等待守护进程:lfd-stationd 起来后自动恢复;socket {})",
            path.display()
        ),
        _ => format!("socket 连接失败:{err}"),
    }
}

// ---------------------------------------------------------------------------
// 设备登记处与 daemon 真实执行面
// ---------------------------------------------------------------------------

use std::sync::{Mutex, MutexGuard};

use lfd_station_protocol::command::{
    CMD_GET_DEVICE_INFO, DeviceInfo, encode_command_frame, parse_device_info,
};

use crate::hid::HidDevice;
use crate::lcd_upload::{ThreadedUploadLauncher, UploadLauncher};
use crate::led::{build_led_request, run_led};
use crate::rumble::run_rumble;
use crate::shared_device::{DEFAULT_REPLY_TIMEOUT, SharedVendor};
use crate::status::StatusCore;
use crate::transport::CommandTransport;
use crate::usbfs::{SysfsUsbFs, UsbFs};

/// 当前中继会话句柄的登记处:监督者接入时登记、拆台时取走;命令路径
/// 从这里拿共享句柄执行(拔插竞态下拿到的是残留 Arc——事务自然报错,
/// 不误伤新会话)。
#[derive(Default)]
pub struct DeviceSlot {
    current: Mutex<Option<Arc<SharedVendor>>>,
}

impl DeviceSlot {
    pub fn new() -> Self {
        Self::default()
    }

    /// 登记一个新打开的设备(包成共享句柄)。
    pub fn install(&self, device: Box<dyn HidDevice>) -> Arc<SharedVendor> {
        let shared = SharedVendor::new(device);
        *self.current_slot() = Some(Arc::clone(&shared));
        shared
    }

    /// 登记一个已建好的共享句柄(监督者自己持有一份用于中继拍)。
    pub fn install_shared(&self, shared: Arc<SharedVendor>) {
        *self.current_slot() = Some(shared);
    }

    /// 取走当前登记(会话结束);返回值供调用方丢弃。
    pub fn take(&self) -> Option<Arc<SharedVendor>> {
        self.current_slot().take()
    }

    /// 当前登记的共享句柄(无会话为 `None`)。
    pub fn shared(&self) -> Option<Arc<SharedVendor>> {
        self.current
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    fn current_slot(&self) -> MutexGuard<'_, Option<Arc<SharedVendor>>> {
        self.current
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// daemon 侧真实执行面:status 走缓存,命令走共享句柄(分时复用)。
pub struct DaemonIpc {
    core: Arc<StatusCore>,
    devices: Arc<DeviceSlot>,
    uploads: Arc<dyn UploadLauncher>,
    /// USB 总线视图(mode 命令族的探测与切回;测试注入假件)。
    usb: Arc<dyn UsbFs>,
}

impl DaemonIpc {
    pub fn new(core: Arc<StatusCore>) -> Self {
        Self::with_parts(
            core,
            Arc::new(DeviceSlot::new()),
            default_upload_launcher(),
            Arc::new(SysfsUsbFs::new()),
        )
    }

    /// 按共享登记处构造(main 接线:监督者与命令路径取同一个登记处)。
    pub fn with_devices(core: Arc<StatusCore>, devices: Arc<DeviceSlot>) -> Self {
        Self::with_parts(
            core,
            devices,
            default_upload_launcher(),
            Arc::new(SysfsUsbFs::new()),
        )
    }

    /// 按注入的上传启动器构造(测试用假件;真实实现后台线程跑
    /// [`lcd_upload::run_upload`])。
    pub fn with_uploads(
        core: Arc<StatusCore>,
        devices: Arc<DeviceSlot>,
        uploads: Arc<dyn UploadLauncher>,
    ) -> Self {
        Self::with_parts(core, devices, uploads, Arc::new(SysfsUsbFs::new()))
    }

    /// 全注入构造(mode 命令族的 usbfs 假件从这里进;其余构造器都
    /// 收敛到这里)。
    pub fn with_parts(
        core: Arc<StatusCore>,
        devices: Arc<DeviceSlot>,
        uploads: Arc<dyn UploadLauncher>,
        usb: Arc<dyn UsbFs>,
    ) -> Self {
        Self {
            core,
            devices,
            uploads,
            usb,
        }
    }

    /// 设备登记处(监督者接线用)。
    pub fn devices(&self) -> &DeviceSlot {
        &self.devices
    }

    /// 强制向设备查询一次 info 并回写缓存(info 命令与缓存过期的
    /// status 共用此路)。
    fn refresh_info(&self) -> Result<DeviceInfo, String> {
        let info = self.query_info()?;
        self.core.set_info(info.clone());
        Ok(info)
    }

    fn query_info(&self) -> Result<DeviceInfo, String> {
        let shared = self.no_device_guard()?;
        let mut transport = shared.transport(DEFAULT_REPLY_TIMEOUT);
        let reply = transport
            .transact(&encode_command_frame(CMD_GET_DEVICE_INFO, &[]))
            .map_err(|err| format!("设备信息查询失败:{err}"))?;
        parse_device_info(&reply)
            .ok_or_else(|| "设备信息应答无法解析(回显不是 236 或帧形态不对)".to_string())
    }

    fn no_device_guard(&self) -> Result<Arc<SharedVendor>, String> {
        self.devices
            .shared()
            .ok_or_else(|| "手柄不在位(等待设备:插上后自动恢复,命令无需重试队列)".to_string())
    }
}

impl IpcHandler for DaemonIpc {
    fn handle(&self, request: Request) -> Response {
        match request {
            Request::Status => {
                // 低速字段:缓存未过期直接答;过期/缺失先向设备问一轮。
                // 查询失败不拖垮快照——设备在位但详情未知也是有效状态
                // (面板显示"在位、详情待取",好过整页报错刷屏)。
                if !self.core.info_fresh() && self.devices.shared().is_some() {
                    let _ = self.refresh_info();
                }
                Response::Ok(self.core.status_v1().to_json())
            }
            Request::Info => match self.refresh_info() {
                Ok(info) => Response::Ok(info_json(&info)),
                Err(message) => Response::Err(message),
            },
            Request::SleepSet { minutes } => {
                // 与 led 同款分时复用:借共享句柄发一条命令、即还;
                // 执行核与 CLI sleep 共用(lfd_stationd::sleep)
                let shared = match self.no_device_guard() {
                    Ok(shared) => shared,
                    Err(message) => return Response::Err(message),
                };
                let mut transport = shared.transport(DEFAULT_REPLY_TIMEOUT);
                match crate::sleep::run_sleep_set(&mut transport, minutes) {
                    Ok(text) => Response::Ok(message_json(text)),
                    Err(err) => Response::Err(format!("睡眠时间设置失败:{err}")),
                }
            }
            Request::Led {
                preset,
                colors,
                speed,
                brightness,
                slot,
            } => {
                let refs: Vec<&str> = colors.iter().map(String::as_str).collect();
                let request = match build_led_request(&preset, &refs, speed, brightness, slot) {
                    Ok(request) => request,
                    Err(message) => return Response::Err(message),
                };
                let shared = match self.no_device_guard() {
                    Ok(shared) => shared,
                    Err(message) => return Response::Err(message),
                };
                let mut transport = shared.transport(DEFAULT_REPLY_TIMEOUT);
                match run_led(&mut transport, &request) {
                    Ok(text) => Response::Ok(message_json(text)),
                    Err(err) => Response::Err(format!("LED 写失败:{err}")),
                }
            }
            Request::LcdStatus => Response::Ok(self.uploads.snapshot().to_json()),
            Request::LcdCancel => match self.uploads.cancel() {
                Ok(()) => Response::Ok(message_json(
                    "已请求取消:上传将中止并自动切回 DInput,\
                     用 lcd_status 轮询终态(退不回时按提示拔插)"
                        .to_string(),
                )),
                Err(message) => Response::Err(message),
            },
            Request::ModeQuery => Response::Ok(crate::mode::mode_report(
                &*self.usb,
                &self.uploads.snapshot(),
            )),
            Request::ModeDinput => {
                // 上传占着 XInput 通道时不得切回(会与上传线程抢设备);
                // 检查先于机器的 USB 探测,不碰总线
                if self.uploads.snapshot().phase.is_active() {
                    return Response::Err(
                        "LCD 上传进行中:XInput 通道被上传占用,结束后再切回;\
                         用 lcd_status 查询进度"
                            .to_string(),
                    );
                }
                // 机器与 CLI mode dinput 共用(发完即返回,不阻塞 socket
                // 线程;04b4:2412 回归由监督者自动接管,面板轮询可见)
                match crate::mode::run_mode_dinput(&*self.usb, None) {
                    Ok(text) => Response::Ok(message_json(text)),
                    Err(err) => Response::Err(err.to_string()),
                }
            }
            Request::LcdUpload { path } => {
                // 忙检查在设备/文件检查之前:正在进行的上传本身就占着
                // XInput 通道,新请求最先知道的事实是"忙着"
                if self.uploads.snapshot().phase.is_active() {
                    return Response::Err("已有 LCD 上传进行中;用 lcd_status 查询进度".to_string());
                }
                let shared = match self.no_device_guard() {
                    Ok(shared) => shared,
                    Err(message) => return Response::Err(message),
                };
                let bytes = match std::fs::read(&path) {
                    Ok(bytes) => bytes,
                    Err(err) => return Response::Err(format!("无法读取图像文件 {path}:{err}")),
                };
                let animation = match lfd_station_screen::convert(&bytes) {
                    Ok(animation) => animation,
                    Err(err) => return Response::Err(format!("图像转换失败:{err}")),
                };
                match self.uploads.launch(shared, animation) {
                    Ok(()) => Response::Ok(message_json(
                        "LCD 上传已开始:上传期间手柄输入暂停(结束后中继自动恢复),\
                         用 lcd_status 轮询进度(帧 x/N、包 y/985)"
                            .to_string(),
                    )),
                    Err(message) => Response::Err(message),
                }
            }
            Request::Rumble {
                left,
                right,
                duration_ms,
            } => {
                let shared = match self.no_device_guard() {
                    Ok(shared) => shared,
                    Err(message) => return Response::Err(message),
                };
                let mut transport = shared.transport(DEFAULT_REPLY_TIMEOUT);
                match run_rumble(
                    &mut transport,
                    left,
                    right,
                    Duration::from_millis(duration_ms),
                ) {
                    Ok(text) => Response::Ok(message_json(text)),
                    Err(err) => Response::Err(format!("震动测试失败:{err}")),
                }
            }
        }
    }
}

/// 默认上传启动器:真实 usbfs + 默认节奏(main 接线与测试构造共用)。
fn default_upload_launcher() -> Arc<dyn UploadLauncher> {
    ThreadedUploadLauncher::new(
        Arc::new(SysfsUsbFs::new()),
        crate::lcd_upload::UploadConfig::default(),
    )
}

/// info 命令的负载:设备派生字段(status 快照的设备半边,单独取用)。
fn info_json(info: &DeviceInfo) -> Json {
    Json::obj(vec![
        ("device_type", Json::Num(info.device_type as f64)),
        ("connection", Json::Num(info.connection as f64)),
        ("battery_level", Json::Num(info.battery_level as f64)),
        ("battery_charging", Json::Bool(info.battery_charging())),
        ("firmware", Json::str(info.firmware_version())),
        ("cpu_type", Json::Num(info.cpu_type as f64)),
    ])
}

/// 文本型命令结果的统一负载。
fn message_json(text: String) -> Json {
    Json::obj(vec![("message", Json::str(text))])
}
