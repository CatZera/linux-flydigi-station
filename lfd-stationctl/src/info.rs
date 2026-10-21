//! `lfd-stationctl info` 子命令:发 `05 EC`,把 236 应答渲染成用户可读输出。
//!
//! 逻辑只面向 [`CommandTransport`](crate::transport::CommandTransport)
//! 编写:测试注入假传输层断言写出的命令字节与格式化结果,不依赖硬件。

use std::io;

use lfd_station_protocol::command::{
    BATTERY_CHARGING, BATTERY_MAX_LEVEL, CMD_GET_DEVICE_INFO, DEVICE_TYPE_APEX4,
    encode_command_frame, parse_device_info,
};

use crate::transport::CommandTransport;

/// 执行 info:返回渲染好的多行文本(调用方负责打印)。
pub fn run_info(transport: &mut dyn CommandTransport) -> io::Result<String> {
    let reply = transport.transact(&encode_command_frame(CMD_GET_DEVICE_INFO, &[]))?;
    let info = parse_device_info(&reply).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "设备信息应答无法解析(回显不是 236 或帧形态不对)",
        )
    })?;
    Ok(format!(
        "设备类型: {}\nMAC: {}\n固件版本: {}\n电量: {}\nCPU: {}\n连接类型: {}\n传感器类型: {}",
        device_type_name(info.device_type),
        mac_text(&info.mac),
        info.firmware_version(),
        battery_text(info.battery_level),
        cpu_name(info.cpu_type),
        connection_name(info.connection),
        info.motion_sensor_type,
    ))
}

/// DeviceType 展示:84 = Apex 4,其余按未知原样给出。
fn device_type_name(device_type: u8) -> String {
    match device_type {
        DEVICE_TYPE_APEX4 => format!("Apex 4 ({device_type})"),
        other => format!("未知 ({other})"),
    }
}

/// MAC 展示:冒号分隔的十六进制对(参考实现 `hex(":")`)。
fn mac_text(mac: &[u8; 4]) -> String {
    mac.iter()
        .map(|b| format!("{b:02x}"))
        .collect::<Vec<_>>()
        .join(":")
}

/// 电量展示:0..5 级;6 = 充电中。刻意不换算百分比——设备语义就是等级,
/// 当百分比读是 flydigictl issue #5 的根因(PROTOCOL.md L157–L159)。
fn battery_text(level: u8) -> String {
    match level {
        BATTERY_CHARGING => "充电中".to_string(),
        other if other <= BATTERY_MAX_LEVEL => {
            format!("{other}/{BATTERY_MAX_LEVEL}(等级,非百分比)")
        }
        other => format!("未知等级 {other}"),
    }
}

/// CPU 型号展示:2 = wch ch573(本机实测),其余原样给出。
fn cpu_name(cpu: u8) -> String {
    match cpu {
        2 => format!("wch ch573 ({cpu})"),
        other => format!("未知 ({other})"),
    }
}

/// 连接类型展示:0 = 2.4G 底座,1 = 有线。
/// 2/3 在 Vader 时代映射里叫 wireless/bluetooth,本机未验证,不展示名。
fn connection_name(connection: u8) -> String {
    match connection {
        0 => format!("2.4G 底座 ({connection})"),
        1 => format!("有线 ({connection})"),
        other => format!("未知 ({other})"),
    }
}
