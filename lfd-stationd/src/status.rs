//! 守护进程状态快照 v1(M4-3 工单 01)。
//!
//! daemon socket 的 status 响应负载。协议契约:**版本化,字段只增不删**
//! ——已有键永不改名/删除,新增字段只能追加;面板与 daemon 可分别升级。
//! 无设备时设备派生字段给 `null`(键仍在,形状稳定),计数与开关给
//! 中性值。金样本在 tests/status.rs 钉死两态形态。

use lfd_station_protocol::command::DeviceInfo;

use crate::json::Json;

/// 当前协议版本(schema 字段值)。
pub const STATUS_SCHEMA_V1: u32 = 1;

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
        let info = |field: fn(&DeviceInfo) -> Json| {
            self.info.as_ref().map(|i| field(i)).unwrap_or(Json::Null)
        };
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
