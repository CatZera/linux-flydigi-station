//! 守护进程 Unix socket 状态/命令服务(M4-3 工单 01 + M1 并发解耦)。
//!
//! 线协议类型与客户端往返已归口 `lfd_station_protocol::ipc`;这里保留
//! 服务端循环(`serve`)与真实执行面(`DaemonIpc`),每条连接起短生命周期
//! 工作线程,并以 `device_lock` 串行化设备事务——`/api/status` 与
//! `/api/lcd_status` 绝不被耗时命令或 32 MiB PNG 解码阻塞。

use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::io::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::Duration;

use lfd_station_device::config_slot::{
    ForceAdaptParams, delete_macro, edit_config_slot, encode_hex, export_fdgprofile_bytes,
    import_fdgprofile_bytes, list_profile_slots, query_module_versions, read_config_snapshot,
    reset_slot_to_factory, save_slot_to_flash, set_adc_calibration, set_forceadapt,
    set_grip_vibration, set_keymap_entry, set_motion_config, set_stick_config, switch_active_slot,
    upsert_macro,
};
use lfd_station_device::hid::HidDevice;
use lfd_station_device::led::{build_led_request, run_led};
use lfd_station_device::mode::{mode_report, run_mode_dinput};
use lfd_station_device::rumble::{RUMBLE_PULSE, run_rumble};
use lfd_station_device::shared_device::{DEFAULT_REPLY_TIMEOUT, SharedVendor};
use lfd_station_device::sleep::run_sleep_set;
use lfd_station_device::transport::CommandTransport;
use lfd_station_device::usbfs::{SysfsUsbFs, UsbFs};
use lfd_station_protocol::command::{
    CMD_GET_DEVICE_INFO, DeviceInfo, encode_command_frame, parse_device_info,
};
use lfd_station_protocol::ipc::{ConfigExportPayload, InfoPayload, MessagePayload};
use lfd_station_protocol::led::{DEFAULT_BRIGHTNESS, DEFAULT_SPEED};
use lfd_station_protocol::profile::ProfileBlob;

pub use lfd_station_protocol::ipc::{
    Request, Response, client_round_trip, socket_path, socket_path_for,
};

use crate::lcd_upload::{ThreadedUploadLauncher, UploadConfig, UploadLauncher, UploadPhase};
use crate::status::StatusCore;

/// 请求的执行者(daemon 真实实现持设备句柄分时复用;测试注入假件)。
pub trait IpcHandler: Send + Sync {
    fn handle(&self, request: Request) -> Response;
}

/// 单个连接读一行的字节上限:请求都是一行小 JSON,超限按坏请求拒绝。
const REQUEST_LINE_LIMIT: usize = 64 * 1024;
/// 客户端连上不发数据的读期限:超时弃线,不占死工作线程。
const CLIENT_READ_TIMEOUT: Duration = Duration::from_secs(5);
/// `poll(POLLIN)` 等待新连接的超时(50 ms,兼顾停机响应与零盲睡延迟)。
const ACCEPT_POLL_TIMEOUT_MS: libc::c_int = 50;
/// 非 `WouldBlock` accept 错误的退避间隔。
const ACCEPT_ERR_BACKOFF: Duration = Duration::from_millis(20);

/// 在 `path` 起 socket 服务,直到 `shutdown` 置位;返回前清理 socket 文件。
///
/// 每条 accepted 连接起一个短生命周期工作线程处理,避免慢命令(PNG
/// 解码、震动睡眠、多包 blob I/O)阻塞后续 `status`/`lcd_status` 轮询。
pub fn serve(
    path: &Path,
    handler: Arc<dyn IpcHandler>,
    shutdown: Arc<AtomicBool>,
) -> io::Result<()> {
    let _ = std::fs::remove_file(path);
    let listener = UnixListener::bind(path)?;
    listener.set_nonblocking(true)?;
    while !shutdown.load(Ordering::Relaxed) {
        match listener.accept() {
            Ok((stream, _)) => {
                let handler = Arc::clone(&handler);
                let _ = thread::Builder::new()
                    .name("lfd-stationd-ipc-conn".into())
                    .spawn(move || {
                        let _ = handle_connection(stream, &*handler);
                    });
            }
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                let mut pfd = libc::pollfd {
                    fd: listener.as_raw_fd(),
                    events: libc::POLLIN,
                    revents: 0,
                };
                // SAFETY: pfd 指向本函数栈上的有效 pollfd,nfds=1
                let _ = unsafe { libc::poll(&mut pfd, 1, ACCEPT_POLL_TIMEOUT_MS) };
            }
            Err(_) => {
                thread::sleep(ACCEPT_ERR_BACKOFF);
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
    let mut stream = reader.into_inner();
    stream.write_all(response.to_line().as_bytes())?;
    stream.flush()
}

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
// 设备登记处与 daemon 真实执行面
// ---------------------------------------------------------------------------

/// 当前中继会话句柄的登记处:监督者接入时登记、拆台时取走;命令路径
/// 从这里拿共享句柄执行。
#[derive(Default)]
pub struct DeviceSlot {
    current: Mutex<Option<Arc<SharedVendor>>>,
}

impl DeviceSlot {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn install(&self, device: Box<dyn HidDevice>) -> Arc<SharedVendor> {
        let shared = SharedVendor::new(device);
        *self.current_slot() = Some(Arc::clone(&shared));
        shared
    }

    pub fn install_shared(&self, shared: Arc<SharedVendor>) {
        *self.current_slot() = Some(shared);
    }

    pub fn take(&self) -> Option<Arc<SharedVendor>> {
        self.current_slot().take()
    }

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

/// daemon 侧真实执行面:status 走缓存(懒刷新使用 `try_lock`),设备变更
/// 命令持 `device_lock` 串行化。
pub struct DaemonIpc {
    core: Arc<StatusCore>,
    devices: Arc<DeviceSlot>,
    uploads: Arc<dyn UploadLauncher>,
    usb: Arc<dyn UsbFs>,
    device_lock: Mutex<()>,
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

    pub fn with_devices(core: Arc<StatusCore>, devices: Arc<DeviceSlot>) -> Self {
        Self::with_parts(
            core,
            devices,
            default_upload_launcher(),
            Arc::new(SysfsUsbFs::new()),
        )
    }

    pub fn with_uploads(
        core: Arc<StatusCore>,
        devices: Arc<DeviceSlot>,
        uploads: Arc<dyn UploadLauncher>,
    ) -> Self {
        Self::with_parts(core, devices, uploads, Arc::new(SysfsUsbFs::new()))
    }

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
            device_lock: Mutex::new(()),
        }
    }

    pub fn devices(&self) -> &DeviceSlot {
        &self.devices
    }

    fn lock_device(&self) -> MutexGuard<'_, ()> {
        self.device_lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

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
                // 使用 try_lock 做懒刷新:若其他线程正在做震动/blob/切模式,
                // status 直接返回当前缓存快照,绝不阻塞轮询。
                if !self.core.info_fresh()
                    && self.devices.shared().is_some()
                    && let Ok(_guard) = self.device_lock.try_lock()
                {
                    let _ = self.refresh_info();
                }
                Response::ok_payload(&self.core.status_v1().to_payload())
            }
            Request::Info => {
                let _guard = self.lock_device();
                match self.refresh_info() {
                    Ok(info) => Response::ok_payload(&info_payload(&info)),
                    Err(message) => Response::Err(message),
                }
            }
            Request::SleepSet { minutes } => {
                let _guard = self.lock_device();
                let shared = match self.no_device_guard() {
                    Ok(shared) => shared,
                    Err(message) => return Response::Err(message),
                };
                let mut transport = shared.transport(DEFAULT_REPLY_TIMEOUT);
                match run_sleep_set(&mut transport, minutes) {
                    Ok(text) => message_response(text),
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
                let request = match build_led_request(
                    &preset,
                    &refs,
                    speed.unwrap_or(DEFAULT_SPEED),
                    brightness.unwrap_or(DEFAULT_BRIGHTNESS),
                    slot.unwrap_or(0),
                ) {
                    Ok(request) => request,
                    Err(message) => return Response::Err(message),
                };
                let _guard = self.lock_device();
                let shared = match self.no_device_guard() {
                    Ok(shared) => shared,
                    Err(message) => return Response::Err(message),
                };
                let mut transport = shared.transport(DEFAULT_REPLY_TIMEOUT);
                match run_led(&mut transport, &request) {
                    Ok(text) => message_response(text),
                    Err(err) => Response::Err(format!("LED 写失败:{err}")),
                }
            }
            Request::LcdStatus => Response::ok_payload(&self.uploads.snapshot().to_payload()),
            Request::LcdCancel => match self.uploads.cancel() {
                Ok(()) => message_response(
                    "已请求取消:上传将中止并自动切回 DInput,\
                     用 lcd_status 轮询终态(退不回时按提示拔插)"
                        .to_string(),
                ),
                Err(message) => Response::Err(message),
            },
            Request::Mode { target: None } => {
                let snap = self.uploads.snapshot();
                let report = mode_report(
                    &*self.usb,
                    snap.phase.is_active(),
                    snap.phase == UploadPhase::NeedsReplug,
                );
                Response::ok_payload(&report)
            }
            Request::Mode { target: Some(t) } => {
                if t != "dinput" {
                    return Response::Err(format!(
                        "mode 的 target 只认 dinput(切回)或省略(查询),实际 {t:?}"
                    ));
                }
                if self.uploads.snapshot().phase.is_active() {
                    return Response::Err(
                        "LCD 上传进行中:XInput 通道被上传占用,结束后再切回;\
                         用 lcd_status 查询进度"
                            .to_string(),
                    );
                }
                let _guard = self.lock_device();
                match run_mode_dinput(&*self.usb, None) {
                    Ok(text) => message_response(text),
                    Err(err) => Response::Err(err.to_string()),
                }
            }
            Request::LcdUpload { path } => {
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
                    Ok(()) => message_response(
                        "LCD 上传已开始:上传期间手柄输入暂停(结束后中继自动恢复),\
                         用 lcd_status 轮询进度(帧 x/N、包 y/985)"
                            .to_string(),
                    ),
                    Err(message) => Response::Err(message),
                }
            }
            Request::Rumble {
                left,
                right,
                duration_ms,
            } => {
                let _guard = self.lock_device();
                let shared = match self.no_device_guard() {
                    Ok(shared) => shared,
                    Err(message) => return Response::Err(message),
                };
                let mut transport = shared.transport(DEFAULT_REPLY_TIMEOUT);
                let ms = duration_ms.unwrap_or(RUMBLE_PULSE.as_millis() as u64);
                match run_rumble(&mut transport, left, right, Duration::from_millis(ms)) {
                    Ok(text) => message_response(text),
                    Err(err) => Response::Err(format!("震动测试失败:{err}")),
                }
            }
            Request::ConfigList => {
                let _guard = self.lock_device();
                let shared = match self.no_device_guard() {
                    Ok(shared) => shared,
                    Err(message) => return Response::Err(message),
                };
                let mut transport = shared.transport(DEFAULT_REPLY_TIMEOUT);
                match list_profile_slots(&mut transport) {
                    Ok(payload) => Response::ok_payload(&payload),
                    Err(err) => Response::Err(format!("读取配置档列表失败:{err}")),
                }
            }
            Request::ConfigUse { slot } => {
                let _guard = self.lock_device();
                let shared = match self.no_device_guard() {
                    Ok(shared) => shared,
                    Err(message) => return Response::Err(message),
                };
                let mut transport = shared.transport(DEFAULT_REPLY_TIMEOUT);
                match switch_active_slot(&mut transport, slot) {
                    Ok(()) => message_response(format!("已切换激活槽 → 槽 {slot}")),
                    Err(err) => Response::Err(format!("切换激活槽失败:{err}")),
                }
            }
            Request::ConfigTitle { slot, title } => {
                let _guard = self.lock_device();
                let shared = match self.no_device_guard() {
                    Ok(shared) => shared,
                    Err(message) => return Response::Err(message),
                };
                let mut transport = shared.transport(DEFAULT_REPLY_TIMEOUT);
                let title_for_msg = title.clone();
                match edit_config_slot(&mut transport, slot, |blob| {
                    let mut profile = ProfileBlob::parse(blob)
                        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
                    profile
                        .write_title(&title)
                        .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
                    Ok(profile.to_blob())
                }) {
                    Ok(res) => message_response(format!(
                        "已更新槽 {slot} 标题为 {title_for_msg:?}(config {}/{} ack, LED {}/{} ack;尚未保存到 flash)",
                        res.cfg_acks, res.cfg_total, res.led_acks, res.led_total
                    )),
                    Err(err) => Response::Err(format!("修改槽位标题失败:{err}")),
                }
            }
            Request::ConfigSave { slot } => {
                let _guard = self.lock_device();
                let shared = match self.no_device_guard() {
                    Ok(shared) => shared,
                    Err(message) => return Response::Err(message),
                };
                let mut transport = shared.transport(DEFAULT_REPLY_TIMEOUT);
                match save_slot_to_flash(&mut transport, slot) {
                    Ok(res) => message_response(format!(
                        "已将槽 {slot} 保存到 flash(id {:02x}{:02x} → {:02x}{:02x})",
                        res.old_hi, res.old_lo, res.new_hi, res.new_lo
                    )),
                    Err(err) => Response::Err(format!("保存到 flash 失败:{err}")),
                }
            }
            Request::ConfigReset { slot } => {
                let _guard = self.lock_device();
                let shared = match self.no_device_guard() {
                    Ok(shared) => shared,
                    Err(message) => return Response::Err(message),
                };
                let mut transport = shared.transport(DEFAULT_REPLY_TIMEOUT);
                match reset_slot_to_factory(&mut transport, slot) {
                    Ok(res) => message_response(format!(
                        "已重置槽 {slot} 为出厂默认(保留标题;config {}/{} ack, LED {}/{} ack;尚未保存到 flash)",
                        res.cfg_acks, res.cfg_total, res.led_acks, res.led_total
                    )),
                    Err(err) => Response::Err(format!("重置槽位失败:{err}")),
                }
            }
            Request::ConfigRead { slot } => {
                let _guard = self.lock_device();
                let shared = match self.no_device_guard() {
                    Ok(shared) => shared,
                    Err(message) => return Response::Err(message),
                };
                let mut transport = shared.transport(DEFAULT_REPLY_TIMEOUT);
                match read_config_snapshot(&mut transport, slot) {
                    Ok(snapshot) => Response::ok_payload(&snapshot),
                    Err(err) => Response::Err(format!("读取槽 {slot} 配置快照失败:{err}")),
                }
            }
            Request::KeymapSet {
                slot,
                key,
                target,
                turbo_enable,
                turbo_freq,
            } => {
                let _guard = self.lock_device();
                let shared = match self.no_device_guard() {
                    Ok(shared) => shared,
                    Err(message) => return Response::Err(message),
                };
                let mut transport = shared.transport(DEFAULT_REPLY_TIMEOUT);
                match set_keymap_entry(
                    &mut transport,
                    slot,
                    &key,
                    &target,
                    turbo_enable.as_deref(),
                    turbo_freq,
                ) {
                    Ok(msg) => message_response(msg),
                    Err(err) => Response::Err(format!("设置按键映射失败:{err}")),
                }
            }
            Request::ForceAdaptSet {
                slot,
                side,
                mode,
                start,
                damping,
                start_force,
                strength,
                freq,
                stroke,
                resistance,
                pos,
                scale,
                block,
                out,
                zero,
                end,
            } => {
                let _guard = self.lock_device();
                let shared = match self.no_device_guard() {
                    Ok(shared) => shared,
                    Err(message) => return Response::Err(message),
                };
                let mut transport = shared.transport(DEFAULT_REPLY_TIMEOUT);
                let params = ForceAdaptParams {
                    start,
                    damping,
                    start_force,
                    strength,
                    freq,
                    stroke,
                    resistance,
                    pos,
                    scale,
                    block,
                    out,
                };
                match set_forceadapt(&mut transport, slot, &side, &mode, &params, zero, end) {
                    Ok(msg) => message_response(msg),
                    Err(err) => Response::Err(format!("设置 ForceAdapt 失败:{err}")),
                }
            }
            Request::MacroWrite {
                slot,
                bind_key,
                enable,
                actions,
                bind_keymap,
            } => {
                let _guard = self.lock_device();
                let shared = match self.no_device_guard() {
                    Ok(shared) => shared,
                    Err(message) => return Response::Err(message),
                };
                let mut transport = shared.transport(DEFAULT_REPLY_TIMEOUT);
                match upsert_macro(&mut transport, slot, &bind_key, &enable, &actions, bind_keymap) {
                    Ok(msg) => message_response(msg),
                    Err(err) => Response::Err(format!("写入宏失败:{err}")),
                }
            }
            Request::MacroDelete { slot, bind_key } => {
                let _guard = self.lock_device();
                let shared = match self.no_device_guard() {
                    Ok(shared) => shared,
                    Err(message) => return Response::Err(message),
                };
                let mut transport = shared.transport(DEFAULT_REPLY_TIMEOUT);
                match delete_macro(&mut transport, slot, &bind_key) {
                    Ok(msg) => message_response(msg),
                    Err(err) => Response::Err(format!("删除宏失败:{err}")),
                }
            }
            Request::ConfigExport { slot } => {
                let _guard = self.lock_device();
                let shared = match self.no_device_guard() {
                    Ok(shared) => shared,
                    Err(message) => return Response::Err(message),
                };
                let mut transport = shared.transport(DEFAULT_REPLY_TIMEOUT);
                match export_fdgprofile_bytes(&mut transport, slot) {
                    Ok(bytes) => {
                        let layout = match (bytes.len(), bytes.first().copied(), bytes.get(1).copied())
                        {
                            (790, Some(0x00), Some(0x03)) => "v3.0",
                            (840, Some(0x01), Some(0x03)) => "v3.1",
                            _ => "unknown",
                        }
                        .to_string();
                        Response::ok_payload(&ConfigExportPayload {
                            slot,
                            layout,
                            len: bytes.len(),
                            blob_hex: encode_hex(&bytes),
                        })
                    }
                    Err(err) => Response::Err(format!("导出槽 {slot} 配置失败:{err}")),
                }
            }
            Request::ConfigImport { slot, blob_hex } => {
                let bytes = match decode_hex(&blob_hex) {
                    Ok(bytes) => bytes,
                    Err(err) => return Response::Err(format!("导入配置 hex 无效:{err}")),
                };
                let _guard = self.lock_device();
                let shared = match self.no_device_guard() {
                    Ok(shared) => shared,
                    Err(message) => return Response::Err(message),
                };
                let mut transport = shared.transport(DEFAULT_REPLY_TIMEOUT);
                match import_fdgprofile_bytes(&mut transport, slot, &bytes) {
                    Ok(msg) => message_response(msg),
                    Err(err) => Response::Err(format!("导入槽 {slot} 配置失败:{err}")),
                }
            }
            Request::LiveInput => Response::ok_payload(&self.core.live_input()),
            Request::StickSet {
                slot,
                side,
                curve,
                dead_zone,
                edge,
                p1x,
                p1y,
                p2x,
                p2y,
            } => {
                let _guard = self.lock_device();
                let shared = match self.no_device_guard() {
                    Ok(shared) => shared,
                    Err(message) => return Response::Err(message),
                };
                let mut transport = shared.transport(DEFAULT_REPLY_TIMEOUT);
                match set_stick_config(
                    &mut transport,
                    slot,
                    &side,
                    &curve,
                    dead_zone,
                    edge,
                    p1x,
                    p1y,
                    p2x,
                    p2y,
                ) {
                    Ok(msg) => message_response(msg),
                    Err(err) => Response::Err(format!("设置摇杆参数失败:{err}")),
                }
            }
            Request::MotionSet {
                slot,
                map_type,
                enable_key1,
                enable_key2,
                enable_type,
                dead_zone,
                sensitivity,
                use_mode,
            } => {
                let _guard = self.lock_device();
                let shared = match self.no_device_guard() {
                    Ok(shared) => shared,
                    Err(message) => return Response::Err(message),
                };
                let mut transport = shared.transport(DEFAULT_REPLY_TIMEOUT);
                match set_motion_config(
                    &mut transport,
                    slot,
                    &map_type,
                    enable_key1,
                    enable_key2,
                    &enable_type,
                    dead_zone,
                    sensitivity,
                    &use_mode,
                ) {
                    Ok(msg) => message_response(msg),
                    Err(err) => Response::Err(format!("设置体感映射失败:{err}")),
                }
            }
            Request::VibrationSet {
                slot,
                enabled,
                left_scale,
                right_scale,
                left_enabled,
                right_enabled,
            } => {
                let _guard = self.lock_device();
                let shared = match self.no_device_guard() {
                    Ok(shared) => shared,
                    Err(message) => return Response::Err(message),
                };
                let mut transport = shared.transport(DEFAULT_REPLY_TIMEOUT);
                match set_grip_vibration(
                    &mut transport,
                    slot,
                    enabled,
                    left_scale,
                    right_scale,
                    left_enabled,
                    right_enabled,
                ) {
                    Ok(msg) => message_response(msg),
                    Err(err) => Response::Err(format!("设置握把震动失败:{err}")),
                }
            }
            Request::AdcCalibrate { open } => {
                let _guard = self.lock_device();
                let shared = match self.no_device_guard() {
                    Ok(shared) => shared,
                    Err(message) => return Response::Err(message),
                };
                let mut transport = shared.transport(DEFAULT_REPLY_TIMEOUT);
                match set_adc_calibration(&mut transport, open) {
                    Ok(msg) => message_response(msg),
                    Err(err) => Response::Err(format!("ADC 校准命令失败:{err}")),
                }
            }
            Request::ModuleVersions => {
                let _guard = self.lock_device();
                let shared = match self.no_device_guard() {
                    Ok(shared) => shared,
                    Err(message) => return Response::Err(message),
                };
                let mut transport = shared.transport(DEFAULT_REPLY_TIMEOUT);
                match query_module_versions(&mut transport) {
                    Ok(mv) => Response::ok_payload(&mv),
                    Err(err) => Response::Err(format!("查询子模组版本失败:{err}")),
                }
            }
        }
    }
}

fn decode_hex(hex: &str) -> Result<Vec<u8>, String> {
    let hex = hex.trim();
    if !hex.len().is_multiple_of(2) {
        return Err("hex 长度必须为偶数".to_string());
    }
    let mut out = Vec::with_capacity(hex.len() / 2);
    for chunk in hex.as_bytes().as_chunks::<2>().0 {
        let s = std::str::from_utf8(chunk).map_err(|_| "hex 含非 UTF-8 字符".to_string())?;
        let byte = u8::from_str_radix(s, 16).map_err(|_| format!("非法 hex 字节 {s:?}"))?;
        out.push(byte);
    }
    Ok(out)
}

fn default_upload_launcher() -> Arc<dyn UploadLauncher> {
    ThreadedUploadLauncher::new(Arc::new(SysfsUsbFs::new()), UploadConfig::default())
}

fn info_payload(info: &DeviceInfo) -> InfoPayload {
    InfoPayload {
        device_type: info.device_type,
        connection: info.connection,
        battery_level: info.battery_level,
        battery_charging: info.battery_charging(),
        firmware: info.firmware_version(),
        cpu_type: info.cpu_type,
    }
}

fn message_response(message: String) -> Response {
    Response::ok_payload(&MessagePayload { message })
}
