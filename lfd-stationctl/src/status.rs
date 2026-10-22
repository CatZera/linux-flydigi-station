//! `lfd-stationctl status`(M4-3 工单 02):读 daemon socket 的终端一行版。
//!
//! 不直连设备(与守护进程的仲裁模型无关):走 lfd-stationd 的 Unix
//! socket 一问一答,守护进程不在/手柄不在都是一句人话,不重试。

use std::path::Path;

use lfd_stationd::ipc::client_round_trip;
use lfd_stationd::json::Json;

/// 默认路径(与守护进程同款解析:`$XDG_RUNTIME_DIR` 退化 `/tmp`)。
pub fn default_socket_path() -> std::path::PathBuf {
    lfd_stationd::ipc::socket_path()
}

/// 读一次 status 并渲染成一行;`Err` 也是一行人话(守护进程不在/应答错)。
pub fn run_status() -> Result<String, String> {
    status_line(&default_socket_path())
}

/// 注入 socket 路径的本体(测试起假服务跑完整往返)。
pub fn status_line(path: &Path) -> Result<String, String> {
    let line = client_round_trip(path, r#"{"type":"status"}"#)?;
    let reply = Json::parse(&line).map_err(|err| format!("守护进程应答不是合法 JSON:{err}"))?;
    if reply.get("ok").and_then(Json::as_bool) != Some(true) {
        let error = reply
            .get("error")
            .and_then(Json::as_str)
            .unwrap_or("未知错误");
        return Err(format!("状态不可用:{error}"));
    }
    let data = reply.get("data").cloned().unwrap_or(Json::Null);
    Ok(render(&data))
}

/// v1 快照 → 一行终端版(在位快照给全字段,无设备给等待句)。
fn render(data: &Json) -> String {
    let present = data
        .get("device_present")
        .and_then(Json::as_bool)
        .unwrap_or(false);
    if !present {
        return "手柄不在位(等待设备:插上后自动恢复)".to_string();
    }
    format!(
        "在位 | 连接:{} | 电量:{} | 固件:{} | 报文率:{} | IMU:{}",
        connection_wording(data.get("connection")),
        battery_wording(data.get("battery_level"), data.get("battery_charging")),
        data.get("firmware")
            .and_then(Json::as_str)
            .unwrap_or("未知"),
        format!(
            "{} Hz",
            data.get("relay_hz").and_then(Json::as_int).unwrap_or(0)
        ),
        if data
            .get("imu_streaming")
            .and_then(Json::as_bool)
            .unwrap_or(false)
        {
            "推流中"
        } else {
            "停"
        },
    )
}

/// 连接类型:0 = 底座,1 = 有线(协议常数,与 info 子命令同源语义)。
fn connection_wording(value: Option<&Json>) -> String {
    match value.and_then(Json::as_int) {
        Some(0) => "底座".to_string(),
        Some(1) => "有线".to_string(),
        Some(other) => format!("未知({other})"),
        None => "未知".to_string(),
    }
}

/// 电量:0–5 级;6 是充电哨兵(不是百分比),转人话。
fn battery_wording(level: Option<&Json>, charging: Option<&Json>) -> String {
    let charging = charging.and_then(Json::as_bool).unwrap_or(false);
    match level.and_then(Json::as_int) {
        Some(6) => "充电中".to_string(),
        Some(other) if charging => "充电中".to_string(),
        Some(other) => format!("{other}/5"),
        None => "未知".to_string(),
    }
}
