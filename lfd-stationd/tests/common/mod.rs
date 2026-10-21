//! 中继管线接缝测试的公共假件:假 uhid 后端(内存实现,系统边界外
//! 替身)与脚本驱动的 vendor 读半边(非阻塞 hidraw 替身)。
//!
//! 假后端记录 CREATE2 参数供断言、收集 send_input 发出的输入报文与
//! GET/SET_REPORT 应答;测试向 `pending_events` 注入"内核侧"事件,
//! 模拟 hid-playstation probe、游戏输出报文等。
//! vendor 读脚本被 lifecycle(会话假件)与 relay(排空假件)共用:
//! 同一条"排队帧 → WouldBlock 静默 → EOF/错误"的读语义只此一份。

#![allow(dead_code)]

use std::collections::VecDeque;
use std::io;
use std::sync::{Arc, Mutex};

use lfd_stationd::uhid::{UhidBackend, UhidDevice, UhidEvent, VirtualDeviceParams};

// ---------------------------------------------------------------------------
// 脚本驱动的 vendor 读(lifecycle 与 relay 共用)
// ---------------------------------------------------------------------------

/// 读脚本的一步。
pub enum ReadStep {
    /// 一份 vendor 报文。
    Bytes(Vec<u8>),
    /// 内核侧关闭(Ok(0))。
    Eof,
    /// 读错误(拔线的 ENODEV 等)。
    Err(io::Error),
}

/// 共享读脚本:多个句柄看到同一条流(监督者打开的会话与测试持有的
/// 视角一致),测试中途可追加(静默窗口后开始推流、宣告 EOF)。
#[derive(Clone, Default)]
pub struct ReadScript(Arc<Mutex<VecDeque<ReadStep>>>);

impl ReadScript {
    /// 追加一步到脚本尾部。
    pub fn push(&self, step: ReadStep) {
        self.0.lock().unwrap().push_back(step);
    }

    fn pop(&self) -> Option<ReadStep> {
        self.0.lock().unwrap().pop_front()
    }
}

/// 模拟非阻塞 hidraw 读:按脚本弹步——Bytes 出一份报文、Eof 出 Ok(0)、
/// Err 上抛;脚本耗尽 = WouldBlock 静默(非阻塞句柄的常态,静默窗口
/// 也在内)。
pub struct ScriptedReads {
    script: ReadScript,
}

impl ScriptedReads {
    /// 挂接一条共享脚本。
    pub fn new(script: ReadScript) -> Self {
        Self { script }
    }
}

impl io::Read for ScriptedReads {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self.script.pop() {
            None => Err(io::Error::new(io::ErrorKind::WouldBlock, "无数据")),
            Some(ReadStep::Bytes(bytes)) => {
                buf[..bytes.len()].copy_from_slice(&bytes);
                Ok(bytes.len())
            }
            Some(ReadStep::Eof) => Ok(0),
            Some(ReadStep::Err(err)) => Err(err),
        }
    }
}

// ---------------------------------------------------------------------------
// 假 uhid 后端
// ---------------------------------------------------------------------------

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
