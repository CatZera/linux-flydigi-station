//! 中继管线接缝(2/3)——设备发现:对着注入的"假 hidraw 集合"测试
//! 遍历 / 匹配 / 缺失三种情形(spec Testing Decisions #2)。
//!
//! 假集合刻意不携带 VID:PID 字段——DInput 模式四接口同 `04b4:2412`,
//! 匹配只允许依赖报表描述符前缀 `06 a0 ff`(见 lfd-station-protocol 金样本)。

use std::cell::Cell;
use std::io::{self, Cursor, Read, Write};
use std::path::PathBuf;

use lfd_station_device::discovery::{discover, find_dinput_vendors};
use lfd_station_device::hid::{HidDevice, HidrawNode, HidrawSource};

/// 接口 2(vendor 0xFFA0)真实描述符,44 字节,逐字转抄 PROTOCOL.md 附录。
const IFACE2_VENDOR_FFA0: &[u8] = &[
    0x06, 0xa0, 0xff, 0x09, 0x01, 0xa1, 0x01, 0x09, 0x03, 0x85, 0x04, 0x15, 0x80, 0x25, 0x7f, 0x35,
    0x00, 0x45, 0xff, 0x75, 0x08, 0x95, 0x1f, 0x81, 0x02, 0x09, 0x05, 0x85, 0x05, 0x15, 0x80, 0x25,
    0x7f, 0x35, 0x00, 0x45, 0xff, 0x75, 0x08, 0x95, 0x1f, 0x91, 0x02, 0xc0,
];

/// 接口 0(gamepad)真实描述符前缀,125 字节原文的前几项足够构成反例。
const IFACE0_GAMEPAD_HEAD: &[u8] = &[0x05, 0x01, 0x09, 0x05, 0xa1, 0x01];

fn node(name: &str, descriptor: &[u8]) -> HidrawNode {
    HidrawNode {
        name: name.to_string(),
        dev_path: PathBuf::from(format!("/dev/{name}")),
        report_descriptor: descriptor.to_vec(),
    }
}

/// 假 hidraw 集合:注入任意节点集合;`deny_open` 模拟 udev 未授权(EACCES)。
struct FakeHidraw {
    nodes: Vec<HidrawNode>,
    deny_open: bool,
    open_attempts: Cell<usize>,
}

impl FakeHidraw {
    fn with(nodes: Vec<HidrawNode>) -> Self {
        Self {
            nodes,
            deny_open: false,
            open_attempts: Cell::new(0),
        }
    }
}

impl HidrawSource for FakeHidraw {
    fn nodes(&self) -> Vec<HidrawNode> {
        self.nodes.clone()
    }

    fn open(&self, _node: &HidrawNode) -> io::Result<Box<dyn HidDevice>> {
        self.open_attempts.set(self.open_attempts.get() + 1);
        if self.deny_open {
            // EACCES = 13:udev 规则未装时 /dev/hidrawN 对普通用户无权限
            return Err(io::Error::from_raw_os_error(13));
        }
        Ok(Box::new(Cursor::new(vec![0u8; 64])))
    }
}

/// 真实打开的设备句柄必须可读可写(读写双向是命令通道与输入流的共同前提)。
#[test]
fn finds_the_only_ffa0_iface_among_all_four_same_id_interfaces() {
    let four_interfaces_of_one_pad = FakeHidraw::with(vec![
        node("hidraw3", IFACE0_GAMEPAD_HEAD),       // 接口 0 gamepad
        node("hidraw4", &[0x05, 0x01, 0x09, 0x02]), // 接口 1 鼠标(构造样本)
        node("hidraw5", IFACE2_VENDOR_FFA0),        // 接口 2 vendor FFA0 ← 目标
        node("hidraw6", &[0x06, 0xee, 0xff, 0x09, 0x01]), // 接口 3 vendor FFEE(构造)
    ]);

    let found = discover(&four_interfaces_of_one_pad)
        .expect("四个同 VID:PID 接口里必须认出唯一的 FFA0 vendor 接口");

    assert_eq!(found.node.name, "hidraw5");
    // "成功打开读写":句柄是活的,读、写都不返回错误(read_exact/write_all
    // 语义:不足量同样算失败,断言比裸 read/write 更严)
    let mut handle = found.device;
    let mut buf = [0u8; 8];
    handle.read_exact(&mut buf).expect("打开后必须可读");
    handle.write_all(&[0x05]).expect("打开后必须可写");
    assert_eq!(
        four_interfaces_of_one_pad.open_attempts.get(),
        1,
        "第一个命中即打开,不应去开其它接口(写错接口会被静默吞掉)"
    );
}

#[test]
fn absent_pad_yields_nothing_without_error() {
    // 缺失情形 A:系统上一个 hidraw 节点都没有
    let empty = FakeHidraw::with(vec![]);
    assert!(discover(&empty).is_none());

    // 缺失情形 B:有别家设备,但没有一个描述符命中
    let others = FakeHidraw::with(vec![
        node("hidraw0", &[0x05, 0x01, 0x09, 0x06]),
        node("hidraw1", IFACE0_GAMEPAD_HEAD),
    ]);
    assert!(discover(&others).is_none());
    assert_eq!(others.open_attempts.get(), 0, "无命中就不应打开任何节点");
}

#[test]
fn matched_but_unopenable_node_is_skipped_quietly() {
    // udev 规则未装(工单 08 前):命中节点但 EACCES —— 安静跳过,不 panic
    let mut locked = FakeHidraw::with(vec![
        node("hidraw5", IFACE2_VENDOR_FFA0),
        node("hidraw7", IFACE2_VENDOR_FFA0),
    ]);
    locked.deny_open = true;

    assert!(discover(&locked).is_none());
    assert_eq!(
        locked.open_attempts.get(),
        2,
        "每个命中节点都尝试过,全部失败后安静返回 None"
    );
}

#[test]
fn picks_lowest_node_number_when_two_pads_present() {
    // 有线 + 底座同时插着:多个命中时按节点号数值序取最小,结果确定,
    // 字典序会把 hidraw10 排在 hidraw2 前面,是错的
    let two_pads = FakeHidraw::with(vec![
        node("hidraw10", IFACE2_VENDOR_FFA0),
        node("hidraw2", IFACE2_VENDOR_FFA0),
    ]);

    let first = discover(&two_pads).unwrap();
    assert_eq!(first.node.name, "hidraw2");
}

#[test]
fn repeated_discovery_is_idempotent() {
    // 插拔后反复运行:同一集合反复发现,结果一致,无残留状态
    let pad = FakeHidraw::with(vec![node("hidraw5", IFACE2_VENDOR_FFA0)]);

    let a = discover(&pad).map(|d| d.node.name);
    let b = discover(&pad).map(|d| d.node.name);
    let c = discover(&pad).map(|d| d.node.name);

    assert_eq!(a, b);
    assert_eq!(b, c);
    assert_eq!(a.as_deref(), Some("hidraw5"));
    // 每次发现都真实重开设备,而不是缓存旧句柄
    assert_eq!(pad.open_attempts.get(), 3);
}

#[test]
fn find_dinput_vendors_sorts_deterministically_without_opening() {
    let mut pads = FakeHidraw::with(vec![
        node("hidraw10", IFACE2_VENDOR_FFA0),
        node("hidraw3", IFACE0_GAMEPAD_HEAD),
        node("hidraw2", IFACE2_VENDOR_FFA0),
    ]);
    pads.deny_open = true;

    let found = find_dinput_vendors(&pads);
    let names: Vec<&str> = found.iter().map(|n| n.name.as_str()).collect();
    assert_eq!(names, vec!["hidraw2", "hidraw10"]);
    assert_eq!(pads.open_attempts.get(), 0, "find_dinput_vendors 绝不能触发 open()");
}
