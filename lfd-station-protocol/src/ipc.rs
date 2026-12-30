//! 守护进程 Unix socket 类型化 IPC 协议(请求/响应/负载与客户端往返)。
//!
//! 所有端(`lfd-stationd`、`lfd-stationctl`、`lfd-station-web`)共同建立在
//! 本模块的强类型契约之上,消除手写 JSON 拼接与多端漂移。

use std::ffi::OsString;
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::profile::{MAX_SLOT, ProfileError, ProfileTitle};

/// socket 路径(读进程环境与真实 uid)。
pub fn socket_path() -> PathBuf {
    let uid = std::fs::metadata("/proc/self")
        .map(|meta| meta.uid())
        .unwrap_or(0);
    socket_path_for(std::env::var_os("XDG_RUNTIME_DIR"), uid)
}

/// 路径解析本体(注入环境值,测试不碰进程环境)。
pub fn socket_path_for(xdg: Option<OsString>, uid: u32) -> PathBuf {
    match xdg {
        Some(dir) => PathBuf::from(dir).join("lfd-station.sock"),
        None => PathBuf::from(format!("/tmp/lfd-station-{uid}.sock")),
    }
}

/// 一行 JSON 请求解析出的命令(与现有 9 条命令 100% 线协议兼容 + M1 Profile 命令)。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Request {
    /// 只读状态快照(v1)。
    Status,
    /// 强制刷新 info 缓存(236 应答)。
    Info,
    /// 设置自动睡眠时间(分钟 0–255)。
    SleepSet { minutes: u8 },
    /// 查询 LCD 上传进度。
    LcdStatus,
    /// 请求取消进行中的 LCD 上传。
    LcdCancel,
    /// 启动 LCD 上传。
    LcdUpload { path: String },
    /// 查询 USB 模式三态或切回 DInput(`target` 省略=查询,`"dinput"`=切回)。
    Mode {
        #[serde(default)]
        target: Option<String>,
    },
    /// 设置灯效(缺省 speed/brightness/slot 由执行层按 CLI 同款缺省补齐)。
    Led {
        preset: String,
        #[serde(default)]
        colors: Vec<String>,
        #[serde(default)]
        speed: Option<u8>,
        #[serde(default)]
        brightness: Option<u8>,
        #[serde(default)]
        slot: Option<u8>,
    },
    /// 震动一发(缺省 duration_ms 由执行层按 `RUMBLE_PULSE` 补齐)。
    Rumble {
        left: u8,
        right: u8,
        #[serde(default)]
        duration_ms: Option<u64>,
    },
    /// 列出 8 个配置档槽位标题与当前激活槽。
    ConfigList,
    /// 切换当前激活配置档槽位(0–7)。
    ConfigUse { slot: u8 },
    /// 修改指定槽位标题(写 RAM blob,需配合 `config_save` 落 flash)。
    ConfigTitle { slot: u8, title: String },
    /// 将指定槽位配置固化到 flash(`05 50 02` → `05 50 03`)。
    ConfigSave { slot: u8 },
    /// 将指定槽位重置为出厂默认布局(写 RAM blob,需配合 `config_save` 落 flash)。
    ConfigReset { slot: u8 },
    /// 读取指定槽位完整配置快照(仅读 config blob)。
    ConfigRead { slot: u8 },
    /// 修改单个按键映射与连发设置(写 RAM blob)。
    KeymapSet {
        slot: u8,
        key: String,
        target: String,
        #[serde(default)]
        turbo_enable: Option<String>,
        #[serde(default)]
        turbo_freq: Option<u8>,
    },
    /// 设置指定侧 ForceAdapt 扳机模式与可选行程参数(写 RAM blob)。
    ForceAdaptSet {
        slot: u8,
        side: String,
        mode: String,
        #[serde(default)]
        start: Option<u8>,
        #[serde(default)]
        damping: Option<u8>,
        #[serde(default)]
        start_force: Option<u8>,
        #[serde(default)]
        strength: Option<u8>,
        #[serde(default)]
        freq: Option<u8>,
        #[serde(default)]
        stroke: Option<u8>,
        #[serde(default)]
        resistance: Option<u8>,
        #[serde(default)]
        pos: Option<u8>,
        #[serde(default)]
        scale: Option<u8>,
        #[serde(default)]
        block: Option<u8>,
        #[serde(default)]
        out: Option<bool>,
        #[serde(default)]
        zero: Option<u8>,
        #[serde(default)]
        end: Option<u8>,
    },
    /// 写入或更新绑定键上的宏(可选同步把键表映射为宏)。
    MacroWrite {
        slot: u8,
        bind_key: String,
        enable: String,
        actions: Vec<MacroActionPayload>,
        #[serde(default)]
        bind_keymap: Option<bool>,
    },
    /// 删除绑定键上的宏。
    MacroDelete { slot: u8, bind_key: String },
    /// 导出指定槽位原始 `.fdgprofile` config blob(hex)。
    ConfigExport { slot: u8 },
    /// 导入 `.fdgprofile` config blob(hex)到指定槽位(保留现有 LED blob)。
    ConfigImport { slot: u8, blob_hex: String },
    /// 无锁快通道查询实时 `0x04` 输入快照与诊断错误面。
    LiveInput,
    /// 设置指定侧摇杆曲线与死区/边缘参数(写 RAM blob)。
    StickSet {
        slot: u8,
        side: String,
        curve: String,
        dead_zone: u8,
        edge: u8,
        p1x: u8,
        p1y: u8,
        p2x: u8,
        p2y: u8,
    },
    /// 设置体感映射参数(写 RAM blob)。
    MotionSet {
        slot: u8,
        map_type: String,
        enable_key1: u8,
        enable_key2: u8,
        enable_type: String,
        dead_zone: u8,
        sensitivity: u8,
        use_mode: String,
    },
    /// 设置握把马达震动强度与开关(写 RAM blob)。
    VibrationSet {
        slot: u8,
        enabled: bool,
        left_scale: u8,
        right_scale: u8,
        #[serde(default)]
        left_enabled: Option<bool>,
        #[serde(default)]
        right_enabled: Option<bool>,
    },
    /// 开启/关闭 ADC 校准窗口(`05 E2 01` / `05 E2 02`,fire-and-forget)。
    AdcCalibrate { open: bool },
    /// 查询各子模组版本(`05 F5 01`)。
    ModuleVersions,
}

impl Request {
    /// 解析一行 JSON 请求;形态不对、类型未知、数值越界都报人话错误。
    pub fn parse(line: &str) -> Result<Request, String> {
        let req: Request = serde_json::from_str(line).map_err(|err| format_parse_error(line, err))?;
        match &req {
            Request::Mode {
                target: Some(target),
            } => match target.as_str() {
                "dinput" => {}
                "xinput" => {
                    return Err(
                        "mode xinput 不走守护进程:守护进程常驻手柄旁、不提供切走;\
                         要变成任何机器都认识的 Xbox 手柄,请用 lfd-stationctl mode xinput"
                            .to_string(),
                    );
                }
                other => {
                    return Err(format!(
                        "mode 的 target 只认 dinput(切回)或省略(查询),实际 {other:?}"
                    ));
                }
            },
            Request::ConfigUse { slot }
            | Request::ConfigSave { slot }
            | Request::ConfigReset { slot }
            | Request::ConfigRead { slot }
            | Request::KeymapSet { slot, .. }
            | Request::ForceAdaptSet { slot, .. }
            | Request::MacroWrite { slot, .. }
            | Request::MacroDelete { slot, .. }
            | Request::ConfigExport { slot }
            | Request::ConfigImport { slot, .. }
            | Request::StickSet { slot, .. }
            | Request::MotionSet { slot, .. }
            | Request::VibrationSet { slot, .. } => {
                if *slot > MAX_SLOT {
                    return Err(ProfileError::SlotOutOfRange { slot: *slot }.to_string());
                }
            }
            Request::ConfigTitle { slot, title } => {
                if *slot > MAX_SLOT {
                    return Err(ProfileError::SlotOutOfRange { slot: *slot }.to_string());
                }
                ProfileTitle::encode(title).map_err(|err| err.to_string())?;
            }
            _ => {}
        }
        Ok(req)
    }
}

fn format_parse_error(line: &str, err: serde_json::Error) -> String {
    if let Ok(val) = serde_json::from_str::<serde_json::Value>(line)
        && let Some(obj) = val.as_object()
    {
        match obj.get("type").and_then(|v| v.as_str()) {
                None => return format!("请求缺少字符串字段 type:{err}"),
                Some(kind)
                    if !matches!(
                        kind,
                        "status"
                            | "info"
                            | "sleep_set"
                            | "lcd_status"
                            | "lcd_cancel"
                            | "lcd_upload"
                            | "mode"
                            | "led"
                            | "rumble"
                            | "config_list"
                            | "config_use"
                            | "config_title"
                            | "config_save"
                            | "config_reset"
                            | "config_read"
                            | "keymap_set"
                            | "force_adapt_set"
                            | "macro_write"
                            | "macro_delete"
                            | "config_export"
                            | "config_import"
                            | "live_input"
                            | "stick_set"
                            | "motion_set"
                            | "vibration_set"
                            | "adc_calibrate"
                            | "module_versions"
                    ) =>
                {
                    return format!(
                        "未知请求类型 {kind:?}\
                         (可选 status/led/rumble/info/sleep_set/lcd_upload/lcd_status/lcd_cancel/mode/config_*)"
                    );
                }
            _ => {}
        }
    }
    format!("请求不是合法 JSON 或字段越界:{err}")
}

/// 一行 JSON 响应:`{"ok":true,"data":…}` 或 `{"ok":false,"error":"…"}`。
#[derive(Debug, Clone, PartialEq)]
pub enum Response {
    Ok(serde_json::Value),
    Err(String),
}

#[derive(Serialize)]
struct OkEnvelope<'a> {
    ok: bool,
    data: &'a serde_json::Value,
}

#[derive(Serialize)]
struct ErrEnvelope<'a> {
    ok: bool,
    error: &'a str,
}

impl Response {
    /// 便捷构造:把任意 `Serialize` 负载包成 `Response::Ok`。
    pub fn ok_payload<T: Serialize>(payload: &T) -> Self {
        match serde_json::to_value(payload) {
            Ok(value) => Response::Ok(value),
            Err(err) => Response::Err(format!("响应序列化失败:{err}")),
        }
    }

    /// 解析服务端返回的一行响应,提取强类型 `data` 或 `error`。
    pub fn parse_data<T: serde::de::DeserializeOwned>(line: &str) -> Result<Result<T, String>, String> {
        #[derive(Deserialize)]
        struct Envelope<D> {
            ok: bool,
            #[serde(default)]
            data: Option<D>,
            #[serde(default)]
            error: Option<String>,
        }
        let env: Envelope<serde_json::Value> =
            serde_json::from_str(line).map_err(|err| format!("守护进程应答不是合法 JSON:{err}"))?;
        if !env.ok {
            return Ok(Err(env.error.unwrap_or_else(|| "未知错误".to_string())));
        }
        let data = env.data.unwrap_or(serde_json::Value::Null);
        let parsed: T = serde_json::from_value(data)
            .map_err(|err| format!("守护进程应答负载格式不符:{err}"))?;
        Ok(Ok(parsed))
    }

    /// 渲染成单行 JSON(带换行,socket 协议一问一答的答半边)。
    pub fn to_line(&self) -> String {
        let json = match self {
            Response::Ok(data) => serde_json::to_string(&OkEnvelope { ok: true, data }),
            Response::Err(message) => serde_json::to_string(&ErrEnvelope {
                ok: false,
                error: message,
            }),
        }
        .unwrap_or_else(|e| format!("{{\"ok\":false,\"error\":\"序列化失败:{e}\"}}"));
        format!("{json}\n")
    }
}

// ---------------------------------------------------------------------------
// 强类型响应负载结构体
// ---------------------------------------------------------------------------

/// `status` v1 快照负载。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusV1Payload {
    pub schema: u32,
    pub version: String,
    pub device_present: bool,
    pub connection: Option<u8>,
    pub battery_level: Option<u8>,
    pub battery_charging: Option<bool>,
    pub firmware: Option<String>,
    pub cpu_type: Option<u8>,
    pub relay_hz: u64,
    pub imu_streaming: bool,
}

/// `info` 命令负载。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InfoPayload {
    pub device_type: u8,
    pub connection: u8,
    pub battery_level: u8,
    pub battery_charging: bool,
    pub firmware: String,
    pub cpu_type: u8,
}

/// `mode` 查询负载。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModeReportPayload {
    pub mode: String,
    pub reason: String,
    pub hint: String,
    pub can_switch_back: bool,
}

/// `lcd_status` 负载。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LcdStatusPayload {
    pub active: bool,
    pub state: String,
    pub frame: u32,
    pub frames_total: u32,
    pub packet: u32,
    pub packets_total: u32,
    pub step: String,
    pub error: Option<String>,
}

/// 文本型命令结果的统一负载。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessagePayload {
    pub message: String,
}

/// 单个配置档槽位信息(`config_list` 成员)。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileSlotInfo {
    pub slot: u8,
    pub kind: String,
    pub title: Option<String>,
    pub active: bool,
}

/// `config_list` 负载。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfigListPayload {
    pub active_slot: Option<u8>,
    pub restored_active_slot: bool,
    pub slots: Vec<ProfileSlotInfo>,
    pub note: String,
}

/// 单个按键映射项(`config_read` 成员)。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyMappingPayload {
    pub key: String,
    pub key_id: u8,
    pub mode: String,
    pub target: String,
    pub turbo_enable: Option<String>,
    pub turbo_freq: Option<u8>,
}

/// 单侧摇杆配置(`config_read` 成员)。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StickPayload {
    pub curve: String,
    pub dead_zone: u8,
    pub p1x: u8,
    pub p1y: u8,
    pub p2x: u8,
    pub p2y: u8,
    pub end: u8,
}

/// 单侧扳机行程与 ForceAdapt 参数(`config_read` 成员)。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TriggerSidePayload {
    pub zero: u8,
    pub end: u8,
    pub mode: String,
    pub mode_type: u8,
    pub raw_params: Vec<u8>,
    pub start: Option<u8>,
    pub damping: Option<u8>,
    pub start_force: Option<u8>,
    pub strength: Option<u8>,
    pub freq: Option<u8>,
    pub stroke: Option<u8>,
    pub resistance: Option<u8>,
    pub pos: Option<u8>,
    pub scale: Option<u8>,
    pub block: Option<u8>,
    pub out: Option<bool>,
}

/// 体感映射配置(`config_read` 成员)。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MotionPayload {
    pub map_type: String,
    pub enable_key1: u8,
    pub enable_key2: u8,
    pub enable_type: String,
    pub dead_zone: u8,
    pub sensitivity: u8,
    pub use_mode: String,
}

/// 单侧握把马达配置(`VibrationPayload` 成员)。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MotorPayload {
    pub enabled: bool,
    pub min: u8,
    pub max: u8,
    pub scale: u8,
}

/// 握把震动配置(`config_read` 成员)。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VibrationPayload {
    pub enabled: bool,
    pub left: MotorPayload,
    pub right: MotorPayload,
}

/// 单步宏动作(`MacroPayload` 与 `macro_write` 共用)。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MacroActionPayload {
    pub delay_ms: u32,
    pub key: String,
    pub event: String,
}

/// 单个宏(`config_read` 成员)。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MacroPayload {
    pub bind_key: String,
    pub enable: String,
    pub total_ms: u32,
    pub actions: Vec<MacroActionPayload>,
}

/// `config_read` 完整配置快照负载。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfigSnapshotPayload {
    pub slot: u8,
    pub proto_version: String,
    pub data_version: u16,
    pub title: String,
    pub keys: Vec<KeyMappingPayload>,
    pub left_stick: StickPayload,
    pub right_stick: StickPayload,
    pub left_trigger: TriggerSidePayload,
    pub right_trigger: TriggerSidePayload,
    pub motion: MotionPayload,
    pub vibration: VibrationPayload,
    pub macros: Vec<MacroPayload>,
}

/// `config_export` 负载。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfigExportPayload {
    pub slot: u8,
    pub layout: String,
    pub len: usize,
    pub blob_hex: String,
}

/// 单帧实时 `0x04` 输入快照(`LiveInputPayload` 成员)。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiveInputFrame {
    pub pressed: Vec<String>,
    pub left_stick: [u8; 2],
    pub right_stick: [u8; 2],
    pub l2: u8,
    pub r2: u8,
    pub gyro: [i16; 3],
    pub accel: [i16; 3],
    pub raw_hex: String,
}

/// `live_input` 无锁快通道响应负载(含诊断错误面)。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiveInputPayload {
    pub present: bool,
    pub seq: u64,
    pub relay_hz: u64,
    pub active_node: Option<String>,
    pub last_open_error: Option<String>,
    pub last_uhid_error: Option<String>,
    pub input: Option<LiveInputFrame>,
}

/// `module_versions` 子模组版本响应负载。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModuleVersionsPayload {
    pub trigger: Option<String>,
    pub screen: Option<String>,
    pub switch: Option<String>,
    pub adc: Option<String>,
    pub nearlink: Option<String>,
    pub raw_hex: String,
}

// ---------------------------------------------------------------------------
// 客户端一问一答往返
// ---------------------------------------------------------------------------

/// 客户端一次请求的整体期限:10s 防线。
const CLIENT_TOTAL_TIMEOUT: Duration = Duration::from_secs(10);

/// 一问一答客户端:连上 `path`、写一行请求、读一行响应。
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

fn daemon_absent_or_failed(path: &Path, err: &io::Error) -> String {
    match err.kind() {
        io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused => format!(
            "守护进程未运行(等待守护进程:lfd-stationd 起来后自动恢复;socket {})",
            path.display()
        ),
        _ => format!("socket 连接失败:{err}"),
    }
}
