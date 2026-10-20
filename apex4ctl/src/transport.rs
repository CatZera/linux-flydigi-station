//! CLI 与设备命令通道之间的传输层接缝。
//!
//! DInput vendor 命令帧为 `05 <cmd>` + 零填充至 12 字节,应答在输入流
//! byte 15 命令回显处对齐(PROTOCOL.md 命令通道章节)。本 trait 只约定
//! "发一条命令帧、收应答字节"的系统边界;全部子命令(info/led/config
//! 等)面向它编写,测试注入 [`FakeTransport`] 断言写出的命令字节与
//! 解析后的输出。真实实现直连 hidraw,并遵守与守护进程的属主仲裁
//! (`apex4d::arbitration` 与 docs/arbitration.md)。

use std::io;

/// 一条 vendor 命令的传输通道。
pub trait CommandTransport {
    /// 发送一条已编码的命令帧(12 字节,`05` 前缀),返回设备应答原始字节。
    fn transact(&mut self, command: &[u8]) -> io::Result<Vec<u8>>;
}

/// 内存假实现:记录写出的命令帧,按序回放注入的应答。
///
/// 供 CLI/协议测试用(spec Testing Decisions #3):不碰硬件,
/// 应答样本来自调研材料记录的真实报文。应答耗尽后返回
/// [`io::ErrorKind::TimedOut`],扮演"设备静默"。
#[derive(Default)]
pub struct FakeTransport {
    sent_frames: Vec<Vec<u8>>,
    replies: std::collections::VecDeque<Vec<u8>>,
}

impl FakeTransport {
    pub fn new() -> Self {
        Self::default()
    }

    /// 注入一条应答;`transact` 按注入顺序逐条取出。
    pub fn push_reply(&mut self, reply: Vec<u8>) {
        self.replies.push_back(reply);
    }

    /// 已写出的全部命令帧(断言用)。
    pub fn sent(&self) -> &[Vec<u8>] {
        &self.sent_frames
    }
}

impl CommandTransport for FakeTransport {
    fn transact(&mut self, command: &[u8]) -> io::Result<Vec<u8>> {
        self.sent_frames.push(command.to_vec());
        self.replies
            .pop_front()
            .ok_or_else(|| io::Error::new(io::ErrorKind::TimedOut, "假传输层:应答已耗尽(设备静默)"))
    }
}
