//! `/dev/uhid` 接缝:内核 uhid 协议的事件编解码 + 虚拟设备抽象。
//!
//! 这是 spec Testing Decisions #2(中继管线接缝)的 uhid 半边:
//! [`UhidBackend`]/[`UhidDevice`] 抽象"创建虚拟设备、送输入报文、
//! 收内核事件、应答 feature report",真实实现走 `/dev/uhid`,
//! 测试注入内存假实现。事件字节布局照抄内核 `uapi/linux/uhid.h`
//! (参考实现 uhid.py 的 ctypes 结构体经真机验证):
//! 每事件 = u32 type + packed union,union 最大成员是
//! `uhid_create2_req`(128+64+64+2+2+4*5+4096 = 4372 字节),
//! 故**每个事件固定 4376 字节**,每次 write 恰好一个完整事件。

use std::io;

/// 单个 uhid 事件的总字节数(type + 最大 union 成员)。
pub const UHID_EVENT_SIZE: usize = 4376;
/// 描述符数据区上限(`HID_MAX_DESCRIPTOR_SIZE`)。
pub const UHID_RD_MAX: usize = 4096;
/// 数据区上限(`HID_MAX_BUFFER_SIZE`)。
pub const UHID_DATA_MAX: usize = 4096;

/// USB 总线(虚拟 DualSense 冒充有线连接)。
pub const BUS_USB: u16 = 0x03;

// 事件类型(uapi/linux/uhid.h)
pub const UHID_DESTROY: u32 = 1;
pub const UHID_START: u32 = 2;
pub const UHID_STOP: u32 = 3;
pub const UHID_OPEN: u32 = 4;
pub const UHID_CLOSE: u32 = 5;
pub const UHID_OUTPUT: u32 = 6;
pub const UHID_GET_REPORT: u32 = 9;
pub const UHID_GET_REPORT_REPLY: u32 = 10;
pub const UHID_CREATE2: u32 = 11;
pub const UHID_INPUT2: u32 = 12;
pub const UHID_SET_REPORT: u32 = 13;
pub const UHID_SET_REPORT_REPLY: u32 = 14;

/// 内核发来的事件(read 侧)。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UhidEvent {
    /// 内核侧驱动已绑定/解绑(`dev_flags` 暂不细解)。
    Start,
    Stop,
    /// 有/无消费者打开设备。
    Open,
    Close,
    /// 游戏/驱动写来的输出报文(震动/自适应扳机,工单 06 消费)。
    Output {
        rtype: u8,
        data: Vec<u8>,
    },
    /// 内核要读 feature report;**必须应答**否则读方永久阻塞,
    /// hid-playstation probe 期靠它取校准/配对/固件三表。
    GetReport {
        id: u32,
        rnum: u8,
        rtype: u8,
    },
    /// 内核要写 feature/output report,同样必须 ack。
    SetReport {
        id: u32,
        rnum: u8,
        rtype: u8,
        data: Vec<u8>,
    },
}

/// union 各成员的字段偏移(packed 布局,勿改——内核 ABI)。
mod offsets {
    // create2: name@4 phys@132 uniq@196 rd_size@260 bus@262
    //          vendor@264 product@268 version@272 country@276 rd_data@280
    // (version/country 恒 0,零填充即值,无需写偏移)
    pub const CREATE2_NAME: usize = 4;
    pub const CREATE2_RD_SIZE: usize = 260;
    pub const CREATE2_BUS: usize = 262;
    pub const CREATE2_VENDOR: usize = 264;
    pub const CREATE2_PRODUCT: usize = 268;
    pub const CREATE2_RD_DATA: usize = 280;
    // input2: size@4 data@6
    pub const INPUT2_SIZE: usize = 4;
    pub const INPUT2_DATA: usize = 6;
    // output: data@4 size@4100 rtype@4102
    pub const OUTPUT_DATA: usize = 4;
    pub const OUTPUT_SIZE: usize = OUTPUT_DATA + super::UHID_DATA_MAX;
    pub const OUTPUT_RTYPE: usize = OUTPUT_SIZE + 2;
    // get_report: id@4 rnum@8 rtype@9
    pub const GET_REPORT_ID: usize = 4;
    pub const GET_REPORT_RNUM: usize = 8;
    // set_report: id@4 rnum@8 rtype@9 size@10 data@12
    pub const SET_REPORT_SIZE: usize = 10;
    pub const SET_REPORT_DATA: usize = 12;
    // get_report_reply: id@4 err@8 size@10 data@12
    pub const REPLY_ID: usize = 4;
    pub const REPLY_ERR: usize = 8;
    pub const REPLY_SIZE: usize = 10;
    pub const REPLY_DATA: usize = 12;
}

fn event_with_type(event_type: u32) -> Vec<u8> {
    let mut buf = vec![0u8; UHID_EVENT_SIZE];
    buf[0..4].copy_from_slice(&event_type.to_le_bytes());
    buf
}

/// 序列化 `UHID_CREATE2`:创建虚拟 HID 设备(名称按 NUL 结尾字符串
/// 截断至 127 字节,描述符长度即 `rd_size`)。
pub fn create2_event(name: &str, vendor: u32, product: u32, report_descriptor: &[u8]) -> Vec<u8> {
    let mut buf = event_with_type(UHID_CREATE2);
    let name_bytes = name.as_bytes();
    let name_len = name_bytes.len().min(127);
    buf[offsets::CREATE2_NAME..offsets::CREATE2_NAME + name_len]
        .copy_from_slice(&name_bytes[..name_len]);
    buf[offsets::CREATE2_RD_SIZE..offsets::CREATE2_RD_SIZE + 2]
        .copy_from_slice(&(report_descriptor.len() as u16).to_le_bytes());
    buf[offsets::CREATE2_BUS..offsets::CREATE2_BUS + 2].copy_from_slice(&BUS_USB.to_le_bytes());
    buf[offsets::CREATE2_VENDOR..offsets::CREATE2_VENDOR + 4]
        .copy_from_slice(&vendor.to_le_bytes());
    buf[offsets::CREATE2_PRODUCT..offsets::CREATE2_PRODUCT + 4]
        .copy_from_slice(&product.to_le_bytes());
    let rd = report_descriptor;
    assert!(rd.len() <= UHID_RD_MAX, "报表描述符超长");
    buf[offsets::CREATE2_RD_DATA..offsets::CREATE2_RD_DATA + rd.len()].copy_from_slice(rd);
    buf
}

/// 序列化 `UHID_INPUT2`:把一份输入报文交给内核(转给所有读方)。
pub fn input2_event(data: &[u8]) -> Vec<u8> {
    assert!(data.len() <= UHID_DATA_MAX, "输入报文超长");
    let mut buf = event_with_type(UHID_INPUT2);
    buf[offsets::INPUT2_SIZE..offsets::INPUT2_SIZE + 2]
        .copy_from_slice(&(data.len() as u16).to_le_bytes());
    buf[offsets::INPUT2_DATA..offsets::INPUT2_DATA + data.len()].copy_from_slice(data);
    buf
}

/// 序序列化 `UHID_GET_REPORT_REPLY`:`err` 非 0 时内核按错误码处理
/// (0xFFFF 即 `-EINVAL`)。
pub fn get_report_reply_event(id: u32, err: u16, data: &[u8]) -> Vec<u8> {
    assert!(data.len() <= UHID_DATA_MAX, "应答数据超长");
    let mut buf = event_with_type(UHID_GET_REPORT_REPLY);
    buf[offsets::REPLY_ID..offsets::REPLY_ID + 4].copy_from_slice(&id.to_le_bytes());
    buf[offsets::REPLY_ERR..offsets::REPLY_ERR + 2].copy_from_slice(&err.to_le_bytes());
    buf[offsets::REPLY_SIZE..offsets::REPLY_SIZE + 2]
        .copy_from_slice(&(data.len() as u16).to_le_bytes());
    buf[offsets::REPLY_DATA..offsets::REPLY_DATA + data.len()].copy_from_slice(data);
    buf
}

/// 序列化 `UHID_SET_REPORT_REPLY`。
pub fn set_report_reply_event(id: u32, err: u16) -> Vec<u8> {
    let mut buf = event_with_type(UHID_SET_REPORT_REPLY);
    buf[offsets::REPLY_ID..offsets::REPLY_ID + 4].copy_from_slice(&id.to_le_bytes());
    buf[offsets::REPLY_ERR..offsets::REPLY_ERR + 2].copy_from_slice(&err.to_le_bytes());
    buf
}

/// 序列化 `UHID_DESTROY`(尽力即可,内核设备消失时写入会失败)。
pub fn destroy_event() -> Vec<u8> {
    event_with_type(UHID_DESTROY)
}

/// 解析内核 → 用户态事件。长度不足或类型未知返回 `None`
/// (调用方跳过,绝不能因此阻塞事件循环)。
pub fn parse_event(buf: &[u8]) -> Option<UhidEvent> {
    if buf.len() < UHID_EVENT_SIZE {
        return None;
    }
    let event_type = u32::from_le_bytes(buf[0..4].try_into().unwrap());
    let u16at = |off: usize| u16::from_le_bytes(buf[off..off + 2].try_into().unwrap());
    let u32at = |off: usize| u32::from_le_bytes(buf[off..off + 4].try_into().unwrap());
    match event_type {
        UHID_START => Some(UhidEvent::Start),
        UHID_STOP => Some(UhidEvent::Stop),
        UHID_OPEN => Some(UhidEvent::Open),
        UHID_CLOSE => Some(UhidEvent::Close),
        UHID_OUTPUT => {
            let size = u16at(offsets::OUTPUT_SIZE) as usize;
            let size = size.min(UHID_DATA_MAX);
            Some(UhidEvent::Output {
                rtype: buf[offsets::OUTPUT_RTYPE],
                data: buf[offsets::OUTPUT_DATA..offsets::OUTPUT_DATA + size].to_vec(),
            })
        }
        UHID_GET_REPORT => Some(UhidEvent::GetReport {
            id: u32at(offsets::GET_REPORT_ID),
            rnum: buf[offsets::GET_REPORT_RNUM],
            rtype: buf[offsets::GET_REPORT_RNUM + 1],
        }),
        UHID_SET_REPORT => {
            let size = (u16at(offsets::SET_REPORT_SIZE) as usize).min(UHID_DATA_MAX);
            Some(UhidEvent::SetReport {
                id: u32at(offsets::GET_REPORT_ID),
                rnum: buf[offsets::GET_REPORT_RNUM],
                rtype: buf[offsets::GET_REPORT_RNUM + 1],
                data: buf[offsets::SET_REPORT_DATA..offsets::SET_REPORT_DATA + size].to_vec(),
            })
        }
        _ => None,
    }
}

/// 创建虚拟设备的参数(真实后端写 `UHID_CREATE2`,假后端记录待断言)。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VirtualDeviceParams {
    /// 设备名(evdev/SDL 显示),如 "Apex 4 (DualSense Edge)"。
    pub name: String,
    pub vendor: u32,
    pub product: u32,
    pub report_descriptor: Vec<u8>,
}

/// 一个已创建的虚拟 HID 设备(系统边界,测试注入假实现)。
///
/// feature report 的查表应答策略在中继层([`crate::relay`]),
/// 这里只做传输:送输入、读事件、写应答。
pub trait UhidDevice {
    /// 送一份输入报文给内核(报告 id 起头的完整字节)。
    fn send_input(&mut self, report: &[u8]) -> io::Result<()>;

    /// 非阻塞读一个内核事件;没有排队事件返回 `Ok(None)`。
    fn read_event(&mut self) -> io::Result<Option<UhidEvent>>;

    /// 应答 `UHID_GET_REPORT`:`err` = 0 带数据,否则 0xFFFF(-EINVAL)。
    fn get_report_reply(&mut self, id: u32, err: u16, data: &[u8]) -> io::Result<()>;

    /// 应答 `UHID_SET_REPORT`。
    fn set_report_reply(&mut self, id: u32, err: u16) -> io::Result<()>;

    /// 销毁虚拟设备;之后 Drop 关闭句柄。
    fn destroy(&mut self) -> io::Result<()>;
}

/// 虚拟设备的来源(系统边界,测试注入假实现)。
pub trait UhidBackend {
    /// 创建虚拟设备(写 `UHID_CREATE2`)。
    fn create(&self, params: &VirtualDeviceParams) -> io::Result<Box<dyn UhidDevice>>;
}
