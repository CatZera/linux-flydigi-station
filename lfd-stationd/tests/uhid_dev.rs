//! /dev/uhid 真实后端的失败路径:无权限/无设备时给出明确错误,不 panic。
//!
//! 正常路径(创建、probe、绑定)需要真机与内核配合,属实机验证项;
//! 这里只锁死"打不开时说人话"。

use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::PermissionsExt;

use lfd_stationd::uhid::{UhidBackend, VirtualDeviceParams};
use lfd_stationd::uhid_dev::DevUhidBackend;

fn params() -> VirtualDeviceParams {
    VirtualDeviceParams {
        name: "Apex 4 (DualSense Edge)".into(),
        vendor: 0x054C,
        product: 0x0DF2,
        report_descriptor: vec![0x06, 0xA0, 0xFF, 0xC0],
    }
}

#[test]
fn missing_uhid_device_reports_module_hint() {
    let backend = DevUhidBackend::with_path("/nonexistent-uhid-node");
    let Err(err) = backend.create(&params()) else {
        panic!("路径不存在应失败");
    };
    assert_eq!(err.kind(), ErrorKind::NotFound);
    let msg = err.to_string();
    assert!(msg.contains("uhid"), "信息应点名 uhid:{msg}");
    assert!(msg.contains("modprobe"), "应提示加载模块:{msg}");
}

#[test]
fn denied_uhid_device_reports_udev_hint() {
    // 自建 000 权限文件模拟 EACCES(非 root 运行时必败)
    let path = std::env::temp_dir().join("lfd-stationd-uhid-eacces-test");
    fs::write(&path, b"").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();

    let backend = DevUhidBackend::with_path(&path);
    let result = backend.create(&params());
    let _ = fs::remove_file(&path);

    match result {
        Err(err) if err.kind() == ErrorKind::PermissionDenied => {
            let msg = err.to_string();
            assert!(msg.contains("uhid"), "信息应点名 uhid:{msg}");
            assert!(msg.contains("udev"), "应提示 udev 授权:{msg}");
        }
        Err(err) => panic!("预期 PermissionDenied,得到 {err:?}"),
        // 以 root 运行测试时 000 权限不拦截;此路径只在正常用户下有意义
        Ok(_) => eprintln!("跳过:当前用户能打开 000 权限文件(root?),EACCES 分支未验证"),
    }
}
