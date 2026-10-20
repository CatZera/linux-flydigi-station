//! CLI 与设备命令通道之间的传输层接缝(空壳)。
//!
//! DInput vendor 命令帧为 `05 <cmd>` + 零填充至 12 字节,应答在输入流
//! byte 15 命令回显处对齐(PROTOCOL.md 命令通道章节)。本 trait 只约定
//! "发一条命令帧、收应答字节"的系统边界;后续工单的子命令(info/led/
//! config 等)全部面向它编写,测试注入假实现断言写出的命令字节与
//! 解析后的输出。真实实现(直连 hidraw,或经 apex4d 仲裁)待后续工单。

use std::io;

/// 一条 vendor 命令的传输通道。
#[allow(dead_code)] // 接缝空壳:首个子命令工单(02 起)开始使用
pub trait CommandTransport {
    /// 发送一条已编码的命令帧(12 字节,05 前缀),返回设备应答原始字节。
    fn transact(&mut self, command: &[u8]) -> io::Result<Vec<u8>>;
}
