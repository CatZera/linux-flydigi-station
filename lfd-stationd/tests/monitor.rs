//! 监听循环的事件语义:手柄出现/移除只在"变更"时报告,其余时刻安静。
//! 这是"手柄不在时安静等待、不刷错误"与"重复运行结果一致"的可测形态。

use std::cell::{Cell, RefCell};
use std::io::{self, Cursor};
use std::path::PathBuf;

use lfd_stationd::hid::{HidDevice, HidrawNode, HidrawSource};
use lfd_stationd::monitor::{Monitor, MonitorEvent};

/// 接口 2(vendor 0xFFA0)真实描述符,44 字节,逐字转抄 PROTOCOL.md 附录。
const IFACE2_VENDOR_FFA0: &[u8] = &[
    0x06, 0xa0, 0xff, 0x09, 0x01, 0xa1, 0x01, 0x09, 0x03, 0x85, 0x04, 0x15, 0x80, 0x25, 0x7f, 0x35,
    0x00, 0x45, 0xff, 0x75, 0x08, 0x95, 0x1f, 0x81, 0x02, 0x09, 0x05, 0x85, 0x05, 0x15, 0x80, 0x25,
    0x7f, 0x35, 0x00, 0x45, 0xff, 0x75, 0x08, 0x95, 0x1f, 0x91, 0x02, 0xc0,
];

/// 可插拔的假集合:测试中途 plug()/unplug(),模拟真实插拔。
struct PluggablePad {
    pad: RefCell<Option<HidrawNode>>,
    deny_open: Cell<bool>,
}

impl PluggablePad {
    fn new() -> Self {
        Self {
            pad: RefCell::new(None),
            deny_open: Cell::new(false),
        }
    }

    fn plug(&self) {
        *self.pad.borrow_mut() = Some(HidrawNode {
            name: "hidraw5".into(),
            dev_path: PathBuf::from("/dev/hidraw5"),
            report_descriptor: IFACE2_VENDOR_FFA0.to_vec(),
        });
    }

    fn unplug(&self) {
        *self.pad.borrow_mut() = None;
    }
}

impl HidrawSource for PluggablePad {
    fn nodes(&self) -> Vec<HidrawNode> {
        self.pad.borrow().clone().into_iter().collect()
    }

    fn open(&self, _node: &HidrawNode) -> io::Result<Box<dyn HidDevice>> {
        if self.deny_open.get() {
            return Err(io::Error::from_raw_os_error(13));
        }
        Ok(Box::new(Cursor::new(vec![0u8; 64])))
    }
}

#[test]
fn reports_only_transitions_around_a_plug_cycle() {
    let sys = PluggablePad::new();
    let mut monitor = Monitor::new();

    // 手柄不在:安静,没有事件,没有错误
    assert_eq!(monitor.poll(&sys), None);
    assert_eq!(monitor.poll(&sys), None);

    // 插上:报告一次出现,带节点信息
    sys.plug();
    match monitor.poll(&sys) {
        Some(MonitorEvent::Appeared { node }) => {
            assert_eq!(node.name, "hidraw5");
            assert_eq!(node.dev_path, PathBuf::from("/dev/hidraw5"));
        }
        other => panic!("插入后必须恰好报告一次出现,得到 {other:?}"),
    }
    // 持续在位:安静(幂等,不重复刷)
    assert_eq!(monitor.poll(&sys), None);
    assert_eq!(monitor.poll(&sys), None);

    // 拔掉:报告一次移除,然后继续安静等待
    sys.unplug();
    assert_eq!(monitor.poll(&sys), Some(MonitorEvent::Disappeared));
    assert_eq!(monitor.poll(&sys), None);

    // 再插上(移除之后):再次报告出现
    sys.plug();
    assert!(matches!(
        monitor.poll(&sys),
        Some(MonitorEvent::Appeared { .. })
    ));
}

#[test]
fn unopenable_pad_stays_quiet_until_permission_arrives() {
    // udev 未授权场景:命中但打不开 → 不报告出现,持续安静
    let sys = PluggablePad::new();
    sys.plug();
    sys.deny_open.set(true);

    let mut monitor = Monitor::new();
    assert_eq!(monitor.poll(&sys), None);
    assert_eq!(monitor.poll(&sys), None);

    // 权限到位(工单 08 装 udev 后):下一次轮询即接入
    sys.deny_open.set(false);
    assert!(matches!(
        monitor.poll(&sys),
        Some(MonitorEvent::Appeared { .. })
    ));
}
