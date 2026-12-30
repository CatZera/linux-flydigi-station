//! usbfs 边界的扫描半边(SysfsUsbFs):在临时目录里伪造一棵
//! `/sys/bus/usb/devices` 树,验证 VID:PID 探测与 /dev/bus/usb 路径解析
//! (文件系统是系统边界,与 tests/sysfs_source.rs 同款手法)。
//!
//! ioctl 半边(detach/claim/URB)是硬件边界,不碰真设备,无单测;
//! 行为移植自实机验证过的 switch-to-dinput.py。

use std::fs;
use std::path::PathBuf;

use lfd_station_device::usbfs::{DINPUT_PID, DINPUT_VID, SysfsUsbFs, UsbFs, XINPUT_PID, XINPUT_VID};

/// 测试用伪树:退出时自动清理。
struct FakeSys {
    root: PathBuf,
}

impl FakeSys {
    fn new(tag: &str) -> Self {
        let root = std::env::temp_dir().join(format!(
            "lfd-stationd-usbfs-test-{tag}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("sys/bus/usb/devices")).unwrap();
        fs::create_dir_all(root.join("dev/bus/usb/001")).unwrap();
        Self { root }
    }

    /// 放一个 USB 设备(目录名模仿真实拓扑,如 `1-3`、`usb1`)。
    fn device(&self, name: &str, vid: u16, pid: u16, bus: u32, dev: u32) {
        let dir = self.root.join(format!("sys/bus/usb/devices/{name}"));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("idVendor"), format!("{vid:04x}")).unwrap();
        fs::write(dir.join("idProduct"), format!("{pid:04x}")).unwrap();
        fs::write(dir.join("busnum"), bus.to_string()).unwrap();
        fs::write(dir.join("devnum"), dev.to_string()).unwrap();
    }

    /// 放 /dev/bus/usb 节点(占位文件,不真开)。
    fn dev_node(&self, bus: u32, dev: u32) -> PathBuf {
        let path = self.root.join(format!("dev/bus/usb/{bus:03}/{dev:03}"));
        fs::write(&path, [0u8; 8]).unwrap();
        path
    }

    fn source(&self) -> SysfsUsbFs {
        SysfsUsbFs::with_roots(self.root.join("sys"), self.root.join("dev"))
    }
}

impl Drop for FakeSys {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// XInput 模式(045e:028e)在总线:present 为真,路径解析到
/// /dev/bus/usb/001/007(busnum/devnum 三位零填充)。
#[test]
fn xinput_enumeration_is_detected_and_resolved() {
    let sys = FakeSys::new("xinput");
    sys.device("1-3", XINPUT_VID, XINPUT_PID, 1, 7);
    sys.dev_node(1, 7);
    let usb = sys.source();

    assert!(usb.present(XINPUT_VID, XINPUT_PID));
    assert_eq!(
        usb.device_path(XINPUT_VID, XINPUT_PID),
        Some(sys.root.join("dev/bus/usb/001/007"))
    );
}

/// DInput 模式(04b4:2412)在总线、XInput 不在:两问各自成真/假,
/// 互不串扰(切换等待的两半边)。
#[test]
fn presence_is_per_vid_pid() {
    let sys = FakeSys::new("dinput");
    sys.device("2-1.2", DINPUT_VID, DINPUT_PID, 2, 12);
    let usb = sys.source();

    assert!(usb.present(DINPUT_VID, DINPUT_PID));
    assert!(!usb.present(XINPUT_VID, XINPUT_PID), "XInput 未枚举");
}

/// 只读不全的条目(集线器无 idVendor 等)安静跳过;整棵树缺失
/// (极端环境)视为没有设备,不报错——与 HidrawSource 的纪律一致。
#[test]
fn incomplete_entries_and_missing_tree_are_quietly_absent() {
    let sys = FakeSys::new("sparse");
    let hub = sys.root.join("sys/bus/usb/devices/usb1");
    fs::create_dir_all(&hub).unwrap(); // 无 idVendor/idProduct
    let usb = sys.source();
    assert!(!usb.present(XINPUT_VID, XINPUT_PID));
    assert!(!usb.present(DINPUT_VID, DINPUT_PID));
    assert_eq!(usb.device_path(XINPUT_VID, XINPUT_PID), None);

    let empty = SysfsUsbFs::with_roots(
        sys.root.join("sys/bus/usb/devices/does-not-exist"),
        sys.root.join("dev"),
    );
    assert!(!empty.present(XINPUT_VID, XINPUT_PID));
}
