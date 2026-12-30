//! 守护进程状态快照 v1(M4-3 工单 01)。
//!
//! daemon socket 的 status 响应负载。协议契约:**版本化,字段只增不删**
//! ——已有键永不改名/删除,新增字段只能追加;面板与 daemon 可分别升级。
//! 无设备时设备派生字段给 `null`(键仍在,形状稳定),计数与开关给
//! 中性值。金样本在 tests/status.rs 钉死两态形态。

use std::sync::{Arc, Mutex};
use std::time::Instant;

use lfd_station_device::config_slot::encode_hex;
use lfd_station_protocol::command::DeviceInfo;
use lfd_station_protocol::ipc::{LiveInputFrame, LiveInputPayload, StatusV1Payload};
use lfd_station_protocol::vendor_input::VendorInput;

use crate::rate::RateCounter;

/// 当前协议版本(schema 字段值)。
pub const STATUS_SCHEMA_V1: u32 = 1;

/// info 低速字段(电量/固件等)的缓存期限;插拔事件另行清缓存。
pub const INFO_CACHE_TTL_MS: u64 = 60_000;

/// 一份 v1 状态快照。
#[derive(Debug, Clone)]
pub struct StatusV1 {
    /// 手柄在位(中继会话进行中)。
    pub present: bool,
    /// 236 应答缓存(电量/固件/CPU/连接);无设备为 `None`。
    pub info: Option<DeviceInfo>,
    /// 中继输入报文率(每秒帧数,滑动窗口)。
    pub relay_hz: u64,
    /// IMU 推流开关:中继在线即推(daemon 不门控 IMU,面板侧只读展示)。
    pub imu_streaming: bool,
}

impl StatusV1 {
    /// 渲染成强类型 v1 负载结构体(字段序即输出序)。
    pub fn to_payload(&self) -> StatusV1Payload {
        let info = self.info.as_ref();
        StatusV1Payload {
            schema: STATUS_SCHEMA_V1,
            version: env!("CARGO_PKG_VERSION").to_string(),
            device_present: self.present,
            connection: info.map(|i| i.connection),
            battery_level: info.map(|i| i.battery_level),
            battery_charging: info.map(|i| i.battery_charging()),
            firmware: info.map(|i| i.firmware_version()),
            cpu_type: info.map(|i| i.cpu_type),
            relay_hz: self.relay_hz,
            imu_streaming: self.imu_streaming,
        }
    }

    /// 渲染成 `serde_json::Value`。
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::to_value(self.to_payload()).expect("StatusV1Payload 必然可序列化")
    }
}

/// 单调毫秒时钟的注入接缝(真实现 [`RealClock`],测试注入步进假钟)。
pub trait Clock: Send + Sync {
    fn now_ms(&self) -> u64;
}

/// 真实时钟:进程内固定零点的单调毫秒。
#[derive(Default)]
pub struct RealClock {
    start: std::sync::OnceLock<Instant>,
}

impl Clock for RealClock {
    fn now_ms(&self) -> u64 {
        self.start.get_or_init(Instant::now).elapsed().as_millis() as u64
    }
}

/// 主循环 → 状态核心的观测接缝(spec Testing Decisions:设备会话/计数
/// 走 trait 注入——真实现更新 [`StatusCore`],生命周期测试注假件)。
pub trait DaemonStatus: Send + Sync {
    /// 中继会话建立(插上):设备在位、info 缓存清零。
    fn session_attached(&self);
    /// 中继会话结束(拔线/开关机):设备不在位、info 缓存清零。
    fn session_detached(&self);
    /// 中继了一帧 vendor 输入(报文率计数)。
    fn input_frame(&self);
    /// 中继了一帧已解码的 vendor 输入(含原始 32 字节快照)。
    fn record_input(&self, _input: &VendorInput, _raw: &[u8; 32]) {
        self.input_frame();
    }
    /// 记录当前正在服务的 hidraw 节点名。
    fn set_active_node(&self, _node: Option<&str>) {}
    /// 记录最近一次打开节点失败的错误。
    fn set_open_error(&self, _node: &str, _error: &str) {}
    /// 记录最近一次创建虚拟设备失败的错误。
    fn set_uhid_error(&self, _error: &str) {}
    /// 清除打开/虚拟设备错误诊断。
    fn clear_errors(&self) {}
}

/// 守护进程的共享状态:主循环观测写入,socket 读快照。
///
/// 所有字段同一把锁、每个入口只做短临界区(读快照/记一笔/翻在位),
/// 不在锁内做设备事务——命令路径先取句柄,事务完再回写缓存。
pub struct StatusCore {
    state: Mutex<StatusState>,
    clock: Box<dyn Clock>,
}

#[derive(Default)]
struct StatusState {
    present: bool,
    info: Option<DeviceInfo>,
    info_at: Option<u64>,
    rate: Option<RateCounter>,
    imu_streaming: bool,
    input_seq: u64,
    last_input: Option<VendorInput>,
    last_raw: Option<[u8; 32]>,
    active_node: Option<String>,
    last_open_error: Option<String>,
    last_uhid_error: Option<String>,
}

impl StatusCore {
    /// 按注入时钟构造(真实主循环用 [`RealClock`])。
    pub fn new(clock: Box<dyn Clock>) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(StatusState::default()),
            clock,
        })
    }

    /// 当前 v1 快照(报文率按当前时刻的滑动窗口计)。
    pub fn status_v1(&self) -> StatusV1 {
        let now = self.clock.now_ms();
        let state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        StatusV1 {
            present: state.present,
            info: state.info.clone(),
            relay_hz: state.rate.as_ref().map_or(0, |rate| rate.rate(now)),
            imu_streaming: state.imu_streaming,
        }
    }

    /// info 缓存是否在位且未过期(过期或缺失时 status 路径重新询问设备)。
    pub fn info_fresh(&self) -> bool {
        let now = self.clock.now_ms();
        let state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        state.present
            && state
                .info_at
                .is_some_and(|at| now.saturating_sub(at) <= INFO_CACHE_TTL_MS)
            && state.info.is_some()
    }

    /// 回写一次 info 查询结果(缓存起点=现在)。
    pub fn set_info(&self, info: DeviceInfo) {
        let now = self.clock.now_ms();
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        state.info = Some(info);
        state.info_at = Some(now);
    }

    /// 无锁快通道的实时 `0x04` 输入快照与诊断错误面。
    pub fn live_input(&self) -> LiveInputPayload {
        let now = self.clock.now_ms();
        let state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let relay_hz = state.rate.as_ref().map_or(0, |rate| rate.rate(now));
        let input = match (state.last_input.as_ref(), state.last_raw.as_ref()) {
            (Some(i), Some(raw)) => Some(build_live_input_frame(i, raw)),
            _ => None,
        };
        LiveInputPayload {
            present: state.present,
            seq: state.input_seq,
            relay_hz,
            active_node: state.active_node.clone(),
            last_open_error: state.last_open_error.clone(),
            last_uhid_error: state.last_uhid_error.clone(),
            input,
        }
    }
}

fn build_live_input_frame(i: &VendorInput, raw: &[u8; 32]) -> LiveInputFrame {
    let mut pressed = Vec::new();
    let buttons = [
        (i.a, "A"),
        (i.b, "B"),
        (i.x, "X"),
        (i.y, "Y"),
        (i.lb, "LB"),
        (i.rb, "RB"),
        (i.l2_pressed || i.l2 > 0, "LT"),
        (i.r2_pressed || i.r2 > 0, "RT"),
        (i.l3, "L3"),
        (i.r3, "R3"),
        (i.dpad_up, "UP"),
        (i.dpad_down, "DOWN"),
        (i.dpad_left, "LEFT"),
        (i.dpad_right, "RIGHT"),
        (i.select, "SELECT"),
        (i.start, "START"),
        (i.home, "HOME"),
        (i.paddles[0], "M1"),
        (i.paddles[1], "M2"),
        (i.paddles[2], "M3"),
        (i.paddles[3], "M4"),
    ];
    for (active, name) in buttons {
        if active {
            pressed.push(name.to_string());
        }
    }
    LiveInputFrame {
        pressed,
        left_stick: [i.left_stick.0, i.left_stick.1],
        right_stick: [i.right_stick.0, i.right_stick.1],
        l2: i.l2,
        r2: i.r2,
        gyro: [i.gyro_pitch, i.gyro_yaw, i.gyro_roll],
        accel: i.accel,
        raw_hex: encode_hex(raw),
    }
}

impl DaemonStatus for StatusCore {
    fn session_attached(&self) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        state.present = true;
        state.imu_streaming = true;
        // 插拔事件刷新:新会话的 info 必须重新问过
        state.info = None;
        state.info_at = None;
        state.rate = Some(RateCounter::new(1000));
    }

    fn session_detached(&self) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        state.present = false;
        state.imu_streaming = false;
        state.info = None;
        state.info_at = None;
        state.rate = None;
        state.last_input = None;
        state.last_raw = None;
        state.active_node = None;
    }

    fn input_frame(&self) {
        let now = self.clock.now_ms();
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(rate) = state.rate.as_mut() {
            rate.record(now);
        }
    }

    fn record_input(&self, input: &VendorInput, raw: &[u8; 32]) {
        let now = self.clock.now_ms();
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(rate) = state.rate.as_mut() {
            rate.record(now);
        }
        state.input_seq = state.input_seq.wrapping_add(1);
        state.last_input = Some(*input);
        state.last_raw = Some(*raw);
    }

    fn set_active_node(&self, node: Option<&str>) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        state.active_node = node.map(ToString::to_string);
    }

    fn set_open_error(&self, node: &str, error: &str) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        state.last_open_error = Some(format!("{node}: {error}"));
    }

    fn set_uhid_error(&self, error: &str) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        state.last_uhid_error = Some(error.to_string());
    }

    fn clear_errors(&self) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        state.last_open_error = None;
        state.last_uhid_error = None;
    }
}
