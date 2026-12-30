//! `lfd-stationctl status`(M4-3 工单 02):读 daemon socket 的终端一行版。
//!
//! 不直连设备(与守护进程的仲裁模型无关):走 `lfd_station_protocol::ipc`
//! 的 Unix socket 一问一答,守护进程不在/手柄不在都是一句人话,不重试。

use std::path::Path;

use lfd_station_protocol::ipc::{Response, StatusV1Payload, client_round_trip, socket_path};

/// 默认路径(与守护进程同款解析:`$XDG_RUNTIME_DIR` 退化 `/tmp`)。
pub fn default_socket_path() -> std::path::PathBuf {
    socket_path()
}

/// 读一次 status 并渲染成一行;`Err` 也是一行人话(守护进程不在/应答错)。
pub fn run_status() -> Result<String, String> {
    status_line(&default_socket_path())
}

/// 注入 socket 路径的本体(测试起假服务跑完整往返)。
pub fn status_line(path: &Path) -> Result<String, String> {
    let line = client_round_trip(path, r#"{"type":"status"}"#)?;
    let data = Response::parse_data::<StatusV1Payload>(&line)?
        .map_err(|error| format!("状态不可用:{error}"))?;
    Ok(render(&data))
}

/// v1 快照 → 一行终端版(在位快照给全字段,无设备给等待句)。
fn render(data: &StatusV1Payload) -> String {
    if !data.device_present {
        return "手柄不在位(等待设备:插上后自动恢复)".to_string();
    }
    format!(
        "在位 | 连接:{} | 电量:{} | 固件:{} | 报文率:{} Hz | IMU:{}",
        connection_wording(data.connection),
        battery_wording(data.battery_level, data.battery_charging),
        data.firmware.as_deref().unwrap_or("未知"),
        data.relay_hz,
        if data.imu_streaming { "推流中" } else { "停" },
    )
}

/// 连接类型:0 = 底座,1 = 有线(协议常数,与 info 子命令同源语义)。
fn connection_wording(value: Option<u8>) -> String {
    match value {
        Some(0) => "底座".to_string(),
        Some(1) => "有线".to_string(),
        Some(other) => format!("未知({other})"),
        None => "未知".to_string(),
    }
}

/// 电量:0–5 级;6 是充电哨兵(不是百分比),转人话。
fn battery_wording(level: Option<u8>, charging: Option<bool>) -> String {
    if charging == Some(true) || level == Some(6) {
        return "充电中".to_string();
    }
    match level {
        Some(level) => format!("{level}/5"),
        None => "未知".to_string(),
    }
}
