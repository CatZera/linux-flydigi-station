//! 中继管线接缝测试的公共假 uhid 后端(内存实现,系统边界外替身)。
//!
//! 假后端记录 CREATE2 参数供断言、收集 send_input 发出的输入报文与
//! GET/SET_REPORT 应答;测试向 `pending_events` 注入"内核侧"事件,
//! 模拟 hid-playstation probe、游戏输出报文等。

#![allow(dead_code)]

use std::collections::VecDeque;
use std::io;
use std::sync::{Arc, Mutex};

use apex4d::uhid::{UhidBackend, UhidDevice, UhidEvent, VirtualDeviceParams};

/// 物理手柄 vendor 通道的写出假件:记录写去的命令帧供断言
/// (中继管线接缝的 hidraw 写半边)。
#[derive(Default, Debug)]
pub struct RecordingVendor {
    /// 每次 write 的完整字节(rumble 转发帧等)。
    pub frames: Vec<Vec<u8>>,
}

impl io::Write for RecordingVendor {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.frames.push(buf.to_vec());
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[derive(Default, Debug)]
pub struct FakeRecords {
    /// 每次 create 的参数(测试断言 Edge 身份)。
    pub creates: Vec<VirtualDeviceParams>,
    /// 发出的输入报文(report id 起头)。
    pub inputs: Vec<Vec<u8>>,
    /// (内核请求 id, err, data) —— GET_REPORT 应答。
    pub get_replies: Vec<(u32, u16, Vec<u8>)>,
    /// (内核请求 id, err) —— SET_REPORT 应答。
    pub set_replies: Vec<(u32, u16)>,
    /// destroy 调用次数。
    pub destroys: usize,
}

#[derive(Clone, Default)]
pub struct FakeUhidBackend {
    pub records: Arc<Mutex<FakeRecords>>,
    /// 新设备的待读事件队列(测试在 create 前或后注入)。
    pub pending_events: Arc<Mutex<VecDeque<UhidEvent>>>,
}

impl FakeUhidBackend {
    /// 注入一个"内核发来"的事件(如 GET_REPORT)。
    pub fn push_event(&self, event: UhidEvent) {
        self.pending_events.lock().unwrap().push_back(event);
    }
}

pub struct FakeUhidDevice {
    records: Arc<Mutex<FakeRecords>>,
    events: Arc<Mutex<VecDeque<UhidEvent>>>,
}

impl UhidBackend for FakeUhidBackend {
    fn create(&self, params: &VirtualDeviceParams) -> io::Result<Box<dyn UhidDevice>> {
        self.records.lock().unwrap().creates.push(params.clone());
        Ok(Box::new(FakeUhidDevice {
            records: Arc::clone(&self.records),
            events: Arc::clone(&self.pending_events),
        }))
    }
}

impl UhidDevice for FakeUhidDevice {
    fn send_input(&mut self, report: &[u8]) -> io::Result<()> {
        self.records.lock().unwrap().inputs.push(report.to_vec());
        Ok(())
    }

    fn read_event(&mut self) -> io::Result<Option<UhidEvent>> {
        Ok(self.events.lock().unwrap().pop_front())
    }

    fn get_report_reply(&mut self, id: u32, err: u16, data: &[u8]) -> io::Result<()> {
        self.records
            .lock()
            .unwrap()
            .get_replies
            .push((id, err, data.to_vec()));
        Ok(())
    }

    fn set_report_reply(&mut self, id: u32, err: u16) -> io::Result<()> {
        self.records.lock().unwrap().set_replies.push((id, err));
        Ok(())
    }

    fn destroy(&mut self) -> io::Result<()> {
        self.records.lock().unwrap().destroys += 1;
        Ok(())
    }
}
