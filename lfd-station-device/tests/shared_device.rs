//! shared_device 接缝(M4-3 工单 01):守护进程共享中继句柄上的命令传输。
//!
//! daemon 只有一个 hidraw fd:中继读与命令写分时复用(短互斥)。命令
//! 传输把非阻塞读轮询成"等应答":回显匹配判据与 CLI 直连传输同一份
//! (写族按族、其余按字面回显),不匹配的帧(普通输入流)在命令期间被
//! 消费丢弃——spec 决策"命令期间中继输入丢弃"。全部走假件,不碰硬件。

use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use lfd_station_protocol::command::{CMD_GET_DEVICE_INFO, encode_command_frame};
use lfd_station_protocol::led::encode_led_write_start;
use lfd_station_device::shared_device::SharedVendor;
use lfd_station_device::transport::CommandTransport;

/// 一帧 byte-15 回显为 `echo` 的 32 字节输入帧。
fn echo_frame(echo: u8) -> Vec<u8> {
    let mut frame = [0u8; 32];
    frame[0] = 0x04;
    frame[15] = echo;
    frame.to_vec()
}

/// 假共享设备:读按共享队列(耗尽 = WouldBlock 静默,非阻塞语义;队列
/// 测试侧可继续投帧,模拟"设备对新命令的应答"),写全记录到共享向量
/// (设备已搬进 SharedVendor,记录仍可从测试侧观察)。
struct FakeDevice {
    incoming: Arc<Mutex<VecDeque<Vec<u8>>>>,
    written: Arc<Mutex<Vec<Vec<u8>>>>,
}

/// 测试侧的设备观察/注入手柄。
#[derive(Clone)]
struct DeviceScript {
    incoming: Arc<Mutex<VecDeque<Vec<u8>>>>,
    written: Arc<Mutex<Vec<Vec<u8>>>>,
}

impl DeviceScript {
    /// 投一帧到输入流(设备吐出/应答到达)。
    fn push(&self, frame: Vec<u8>) {
        self.incoming.lock().unwrap().push_back(frame);
    }

    /// 已写出的全部命令帧。
    fn sent(&self) -> Vec<Vec<u8>> {
        self.written.lock().unwrap().clone()
    }
}

impl FakeDevice {
    fn with(frames: impl IntoIterator<Item = Vec<u8>>) -> (Self, DeviceScript) {
        let incoming = Arc::new(Mutex::new(frames.into_iter().collect::<VecDeque<_>>()));
        let written = Arc::new(Mutex::new(Vec::new()));
        (
            Self {
                incoming: Arc::clone(&incoming),
                written: Arc::clone(&written),
            },
            DeviceScript { incoming, written },
        )
    }
}

impl Read for FakeDevice {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self.incoming.lock().unwrap().pop_front() {
            Some(frame) => {
                buf[..frame.len()].copy_from_slice(&frame);
                Ok(frame.len())
            }
            None => Err(io::Error::new(io::ErrorKind::WouldBlock, "无数据")),
        }
    }
}

impl Write for FakeDevice {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.written.lock().unwrap().push(buf.to_vec());
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// 命令应答等待期限(测试用短值;真实默认见 shared_device 模块)。
const TEST_TIMEOUT: Duration = Duration::from_millis(150);

#[test]
fn transact_waits_for_the_matching_echo_and_discards_other_frames() {
    let (device, script) = FakeDevice::with([echo_frame(0x00), echo_frame(CMD_GET_DEVICE_INFO)]);
    let vendor = SharedVendor::new(Box::new(device));
    {
        let mut transport = vendor.transport(TEST_TIMEOUT);
        let reply = transport
            .transact(&encode_command_frame(CMD_GET_DEVICE_INFO, &[]))
            .expect("回显 236 的帧必须等到");
        assert_eq!(reply, echo_frame(CMD_GET_DEVICE_INFO));
        // 写出:05 EC 零填充 12 字节,仅此一帧
        assert_eq!(
            script.sent(),
            vec![encode_command_frame(CMD_GET_DEVICE_INFO, &[]).to_vec()]
        );
        // 命令期间的非应答帧已被消费:排空读不到任何残留
        transport.drain_pending();
    }
    // 中继再看不见被丢弃的帧:没有新应答时下一次事务必须超时
    let err = vendor
        .transport(TEST_TIMEOUT)
        .transact(&encode_command_frame(CMD_GET_DEVICE_INFO, &[]))
        .expect_err("丢弃的帧不复活");
    assert_eq!(err.kind(), io::ErrorKind::TimedOut, "{err}");
}

#[test]
fn write_family_commands_match_any_write_ack_echo() {
    // LED start(05 E7)的 ack 回显族是 {234,231,51}:回显 234 也算命中
    let (device, script) = FakeDevice::with([echo_frame(234)]);
    let vendor = SharedVendor::new(Box::new(device));
    let mut transport = vendor.transport(TEST_TIMEOUT);

    let start = encode_led_write_start(0, 50);
    let reply = transport
        .transact(&start)
        .expect("写应答族回显必须被认作 ack");
    assert_eq!(reply, echo_frame(234));
    assert_eq!(script.sent(), vec![start.to_vec()]);
}

#[test]
fn send_writes_without_waiting_for_any_reply() {
    // 震动(05 0F)不回显:send 只写不等,脚本空着也不超时
    let (device, script) = FakeDevice::with([]);
    let vendor = SharedVendor::new(Box::new(device));
    let mut transport = vendor.transport(TEST_TIMEOUT);

    transport
        .send(&encode_command_frame(0x0f, &[0x64, 0xc8]))
        .expect("send 不等应答,静默设备也不报错");
    assert_eq!(
        script.sent(),
        vec![encode_command_frame(0x0f, &[0x64, 0xc8]).to_vec()]
    );
}

#[test]
fn silent_device_times_out_with_a_clear_error() {
    let (device, _script) = FakeDevice::with([]);
    let vendor = SharedVendor::new(Box::new(device));
    let mut transport = vendor.transport(Duration::from_millis(30));

    let err = transport
        .transact(&encode_command_frame(CMD_GET_DEVICE_INFO, &[]))
        .expect_err("设备静默必须超时");
    assert_eq!(err.kind(), io::ErrorKind::TimedOut, "{err}");
}

#[test]
fn drain_pending_discards_queued_frames_for_the_next_transaction() {
    let (device, script) = FakeDevice::with([echo_frame(234), echo_frame(234)]);
    let vendor = SharedVendor::new(Box::new(device));
    let mut transport = vendor.transport(TEST_TIMEOUT);
    transport.drain_pending();
    // 排空只丢"当前可读"的帧:设备对将来命令的应答不受影响
    script.push(echo_frame(CMD_GET_DEVICE_INFO));
    let reply = transport
        .transact(&encode_command_frame(CMD_GET_DEVICE_INFO, &[]))
        .expect("排空后等到的必须是新应答");
    assert_eq!(reply, echo_frame(CMD_GET_DEVICE_INFO));
}
