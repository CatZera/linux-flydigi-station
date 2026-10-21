//! 守护进程状态快照 v1(M4-3 工单 01)。
//!
//! daemon socket 的 status 响应负载。协议契约:**版本化,字段只增不删**
//! ——已有键永不改名/删除,新增字段只能追加;面板与 daemon 可分别升级。
//! 无设备时设备派生字段给 `null`(键仍在,形状稳定),计数与开关给
//! 中性值。金样本在 tests/status.rs 钉死两态形态。

use std::sync::{Arc, Mutex};
use std::time::Instant;

use lfd_station_protocol::command::DeviceInfo;

use crate::json::Json;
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
    /// 渲染成 v1 JSON 对象(字段序即输出序,见金样本)。
    pub fn to_json(&self) -> Json {
        let info =
            |field: fn(&DeviceInfo) -> Json| self.info.as_ref().map(field).unwrap_or(Json::Null);
        Json::obj(vec![
            ("schema", Json::Num(STATUS_SCHEMA_V1 as f64)),
            ("version", Json::str(env!("CARGO_PKG_VERSION"))),
            ("device_present", Json::Bool(self.present)),
            ("connection", info(|i| Json::Num(i.connection as f64))),
            ("battery_level", info(|i| Json::Num(i.battery_level as f64))),
            (
                "battery_charging",
                info(|i| Json::Bool(i.battery_charging())),
            ),
            ("firmware", info(|i| Json::str(i.firmware_version()))),
            ("cpu_type", info(|i| Json::Num(i.cpu_type as f64))),
            ("relay_hz", Json::Num(self.relay_hz as f64)),
            ("imu_streaming", Json::Bool(self.imu_streaming)),
        ])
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
}
