//! sysfs 真实后端:在临时目录里伪造一棵 `/sys/class/hidraw` 树与
//! `/dev/hidrawN` 设备文件,验证真实扫描/解析路径(文件系统是系统边界)。

use std::fs;
use std::path::PathBuf;

use lfd_station_device::discovery::discover;
use lfd_station_device::hid::HidrawSource;
use lfd_station_device::sysfs::SysfsHidrawSource;

/// 接口 2(vendor 0xFFA0)真实描述符,44 字节,逐字转抄 PROTOCOL.md 附录。
const IFACE2_VENDOR_FFA0: &[u8] = &[
    0x06, 0xa0, 0xff, 0x09, 0x01, 0xa1, 0x01, 0x09, 0x03, 0x85, 0x04, 0x15, 0x80, 0x25, 0x7f, 0x35,
    0x00, 0x45, 0xff, 0x75, 0x08, 0x95, 0x1f, 0x81, 0x02, 0x09, 0x05, 0x85, 0x05, 0x15, 0x80, 0x25,
    0x7f, 0x35, 0x00, 0x45, 0xff, 0x75, 0x08, 0x95, 0x1f, 0x91, 0x02, 0xc0,
];

const IFACE0_GAMEPAD_HEAD: &[u8] = &[0x05, 0x01, 0x09, 0x05, 0xa1, 0x01];

/// 测试用伪树:退出时自动清理。
struct FakeSys {
    root: PathBuf,
}

impl FakeSys {
    fn new(tag: &str) -> Self {
        let root = std::env::temp_dir().join(format!(
            "lfd-stationd-sysfs-test-{tag}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("sys/class/hidraw")).unwrap();
        fs::create_dir_all(root.join("dev")).unwrap();
        Self { root }
    }

    /// 放一个能读出报表描述符的 hidraw 节点。
    fn node(&self, name: &str, descriptor: &[u8]) {
        let dir = self.root.join(format!("sys/class/hidraw/{name}/device"));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("report_descriptor"), descriptor).unwrap();
    }

    /// 放一个读不出报表描述符的 hidraw 节点(异常/未就绪)。
    fn node_without_descriptor(&self, name: &str) {
        fs::create_dir_all(self.root.join(format!("sys/class/hidraw/{name}/device"))).unwrap();
    }

    /// 放 /dev/hidrawN 设备文件。
    fn dev_node(&self, name: &str) -> PathBuf {
        let path = self.root.join(format!("dev/{name}"));
        fs::write(&path, [0u8; 64]).unwrap();
        path
    }

    fn source(&self) -> SysfsHidrawSource {
        SysfsHidrawSource::with_roots(self.root.join("sys"), self.root.join("dev"))
    }
}

impl Drop for FakeSys {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn scans_every_readable_descriptor_in_sysfs() {
    let sys = FakeSys::new("scan");
    sys.node("hidraw3", IFACE0_GAMEPAD_HEAD);
    sys.node("hidraw5", IFACE2_VENDOR_FFA0);
    sys.node_without_descriptor("hidraw7");
    sys.dev_node("hidraw3");
    sys.dev_node("hidraw5");

    let mut nodes = sys.source().nodes();
    nodes.sort_by(|a, b| a.name.cmp(&b.name));

    // 读得到描述符的两个节点都在,内容逐字节一致
    assert_eq!(nodes.len(), 2, "读不出描述符的 hidraw7 必须安静略过");
    assert_eq!(nodes[0].name, "hidraw3");
    assert_eq!(nodes[0].report_descriptor, IFACE0_GAMEPAD_HEAD);
    assert_eq!(nodes[1].name, "hidraw5");
    assert_eq!(nodes[1].report_descriptor, IFACE2_VENDOR_FFA0);
    assert_eq!(nodes[1].dev_path, sys.root.join("dev/hidraw5"));
}

#[test]
fn discovers_and_opens_the_ffa0_node_through_real_paths() {
    let sys = FakeSys::new("discover");
    sys.node("hidraw3", IFACE0_GAMEPAD_HEAD);
    sys.node("hidraw5", IFACE2_VENDOR_FFA0);
    sys.dev_node("hidraw3");
    sys.dev_node("hidraw5");

    let found = discover(&sys.source()).expect("伪树上必须找到 FFA0 节点并打开");
    assert_eq!(found.node.name, "hidraw5");
}

#[test]
fn permission_denied_dev_node_is_skipped_without_error() {
    // 真实 EACCES(测试进程非 root,chmod 000 即可制造):
    // 命中节点但 /dev/hidrawN 无权限 → 安静跳过,discover 返回 None
    let sys = FakeSys::new("eacces");
    sys.node("hidraw5", IFACE2_VENDOR_FFA0);
    let dev = sys.dev_node("hidraw5");
    let mut perms = fs::metadata(&dev).unwrap().permissions();
    use std::os::unix::fs::PermissionsExt;
    perms.set_mode(0o000);
    fs::set_permissions(&dev, perms).unwrap();

    let found = discover(&sys.source());
    assert!(
        found.is_none(),
        "无权限节点必须安静跳过;实际拿到:{:?}",
        found.map(|d| d.node.name)
    );
}

#[test]
fn empty_sysfs_yields_no_nodes() {
    // 手柄不在:整棵树是空的,安静返回空集合
    let sys = FakeSys::new("empty");
    assert!(sys.source().nodes().is_empty());
    assert!(discover(&sys.source()).is_none());
}

#[test]
fn trait_open_nonblocking_returns_an_idle_stream_not_a_blocking_one() {
    // 中继会话是轮询驱动的:vendor 句柄必须非阻塞打开,空闲流上读
    // 立即 EAGAIN,而不是把会话挂死。用空 FIFO 当"设备在位但无数据"
    // 的真实空闲流,经 trait 对象强制走 HidrawSource::open_nonblocking。
    use std::ffi::CString;
    use std::io::Read;
    use std::os::unix::ffi::OsStrExt;
    use std::sync::mpsc;
    use std::time::Duration;

    use lfd_station_device::hid::{HidDevice, HidrawNode, HidrawSource};

    let sys = FakeSys::new("nonblock");
    sys.node("hidraw5", IFACE2_VENDOR_FFA0);
    let fifo = sys.root.join("dev/hidraw5");
    let c_fifo = CString::new(fifo.as_os_str().as_bytes()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o644) }, 0);

    let node = HidrawNode {
        name: "hidraw5".into(),
        dev_path: fifo,
        report_descriptor: IFACE2_VENDOR_FFA0.to_vec(),
    };
    let source = sys.source();
    let dyn_source: &dyn HidrawSource = &source;
    let mut handle: Box<dyn HidDevice> = dyn_source.open_nonblocking(&node).unwrap();

    // 在旁路线程里读并限时等待:阻塞实现会让本测试失败(而不是挂死)
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut buf = [0u8; 8];
        let _ = tx.send(handle.read(&mut buf).map_err(|err| err.kind()));
    });
    match rx.recv_timeout(Duration::from_millis(500)) {
        Ok(Err(std::io::ErrorKind::WouldBlock)) => {} // 期望:立即 EAGAIN
        other => panic!("非阻塞句柄在空闲流上必须立即 EAGAIN(WouldBlock),得到:{other:?}"),
    }
}
