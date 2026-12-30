//! status 接缝(M4-3 工单 01):v1 状态快照的金样本。
//!
//! 协议契约"字段只增不删"靠金样本钉死:两态(有设备/无设备)的 JSON
//! 形态逐字节固定,面板与 daemon 可分别升级。设备信息字段值来自
//! DeviceInfo(236 应答解码,字段语义见协议 crate);金样本里的数值是
//! 手写的独立字面值,不是从实现回读的。

use lfd_station_protocol::command::DeviceInfo;
use lfd_stationd::status::StatusV1;

/// 一台有线连接的 Apex 4:电量 5 级、固件 6.8.3.6、wch ch573。
fn wired_apex4() -> DeviceInfo {
    DeviceInfo {
        device_type: 84,
        mac: [0x1a, 0x2b, 0x3c, 0x4d],
        firmware: [0x36, 0x68], // 展开序 H2.H1.L2.L1 = 6.8.3.6
        battery_level: 5,
        cpu_type: 2,
        connection: 1,
        motion_sensor_type: 2,
    }
}

#[test]
fn golden_status_with_a_present_device() {
    let status = StatusV1 {
        present: true,
        info: Some(wired_apex4()),
        relay_hz: 998,
        imu_streaming: true,
    };
    assert_eq!(
        serde_json::to_string(&status.to_payload()).unwrap(),
        "{\"schema\":1,\"version\":\"0.1.0\",\"device_present\":true,\"connection\":1,\
         \"battery_level\":5,\"battery_charging\":false,\"firmware\":\"6.8.3.6\",\
         \"cpu_type\":2,\"relay_hz\":998,\"imu_streaming\":true}"
    );
}

#[test]
fn golden_status_with_no_device() {
    let status = StatusV1 {
        present: false,
        info: None,
        relay_hz: 0,
        imu_streaming: false,
    };
    assert_eq!(
        serde_json::to_string(&status.to_payload()).unwrap(),
        "{\"schema\":1,\"version\":\"0.1.0\",\"device_present\":false,\"connection\":null,\
         \"battery_level\":null,\"battery_charging\":null,\"firmware\":null,\
         \"cpu_type\":null,\"relay_hz\":0,\"imu_streaming\":false}"
    );
}

#[test]
fn charging_battery_is_reported_as_level_six_and_a_flag() {
    let mut info = wired_apex4();
    info.battery_level = 6; // 充电中哨兵
    let status = StatusV1 {
        present: true,
        info: Some(info),
        relay_hz: 0,
        imu_streaming: true,
    };
    let dumped = serde_json::to_string(&status.to_payload()).unwrap();
    assert!(
        dumped.contains("\"battery_level\":6"),
        "哨兵原样给出:{dumped}"
    );
    assert!(
        dumped.contains("\"battery_charging\":true"),
        "充电标志:{dumped}"
    );
}
