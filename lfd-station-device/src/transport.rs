//! 设备命令通道的传输层接缝(CLI 直连与守护进程共享句柄两条路共用)。
//!
//! DInput vendor 命令帧为 `05 <cmd>` + 零填充至 12 字节,应答在输入流
//! byte 15 命令回显处对齐(PROTOCOL.md 命令通道章节)。本 trait 只约定
//! "发一条命令帧、收应答字节"的系统边界;全部子命令(info/led/config
//! 等)面向它编写,测试注入 [`FakeTransport`] 断言写出的命令字节与
//! 解析后的输出。真实实现 [`HidrawTransport`] 直连 hidraw(CLI 路径),
//! 并遵守属主仲裁(`crate::arbitration` 与 docs/arbitration.md);
//! 守护进程对中继句柄的分时复用传输见 ipc 模块的同名适配。

use std::io;
use std::time::{Duration, Instant};

use crate::arbitration::DeviceClaim;
use crate::discovery::find_dinput_vendors;
use crate::hid::HidrawSource;
use lfd_station_protocol::command::{
    CMD_REPORT_ID, COMMAND_FRAME_LEN, PARCEL_FRAME_LEN, command_echo, expects_write_ack,
    is_payload_echo, is_write_ack_echo,
};

/// 一条 vendor 命令的传输通道。
pub trait CommandTransport {
    /// 发送一条已编码的命令帧(12 字节,`05` 前缀),返回设备应答原始字节。
    ///
    /// 应答以输入流 byte 15 的命令回显对齐(命令 id 在参考实现的回显
    /// 集合 `(EC,EB,EA,E7,E5,33,11)` 内时使用)。
    fn transact(&mut self, command: &[u8]) -> io::Result<Vec<u8>>;

    /// 排空输入队列里尚未消费的帧,丢弃之。
    ///
    /// blob 读的防护动作(笔记 07 §8 陷阱 1):读完一个 blob 后设备可能
    /// 再吐 1–2 个旧 parcel,不排空会被下一次读的组装器吃掉(串槽)。
    /// 每次 blob 读收尾(最后 parcel 后约 30 ms)排空一次。
    fn drain_pending(&mut self);

    /// 不发新命令,等下一条回显为 `cmd` 的应答帧。
    ///
    /// blob 读 = 一条命令换一串 parcel 应答:首条经 [`Self::transact`]
    /// 取回,后续 parcel 逐条经此方法等待;回显不符的帧(普通输入流)
    /// 一律跳过。
    fn wait_reply(&mut self, cmd: u8) -> io::Result<Vec<u8>>;

    /// 只写不等回显:发一条命令帧后立即返回。
    ///
    /// 给不回显的命令用——典型是 `05 0F` 震动(参考实现 fire-and-forget,
    /// 0x0F 不在回显集合里,走 [`Self::transact`] 只会白等超时)。写入
    /// 失败(设备拔出等)照常报错。
    fn send(&mut self, command: &[u8]) -> io::Result<()>;

    /// 发命令并等一条 payload 回显在**偏移 3** 的应答(F2 族)。
    ///
    /// 这些命令的应答不走 byte-15 回显(0xF2 不在集合里),以帧偏移 3
    /// 起与 `echo` 前缀逐字节相等判别(如睡眠时间读的 `[0xF2, 0x03]`)。
    /// 返回匹配的整帧,其余输入流帧在期限内照常跳过。
    fn transact_payload_echo(&mut self, command: &[u8], echo: &[u8]) -> io::Result<Vec<u8>>;
}

/// 校验一条出帧确实是命令形态,返回命令字节。两种合法形态:
///
/// - 12 字节短命令:`05 <cmd> <args…>` 零填充;
/// - 14 字节分块写序列帧:判据归一在协议侧 [`expects_write_ack`]
///   (start 帧必须是写族命令 `05 EA`/`05 E7` 起头的零尾帧,data 帧
///   byte 12 必须是 A0 标记)——校验与应答等待共用同一条族判据,
///   不在这里复述一份宽松的帧形状。
pub(crate) fn validate_command_frame(command: &[u8]) -> io::Result<u8> {
    let valid = !command.is_empty()
        && command[0] == CMD_REPORT_ID
        && match command.len() {
            COMMAND_FRAME_LEN => true,
            PARCEL_FRAME_LEN => expects_write_ack(command),
            _ => false,
        };
    if !valid {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "命令帧必须为 {COMMAND_FRAME_LEN} 字节 05 前缀,或 {PARCEL_FRAME_LEN} 字节 \
                 分块写序列帧(05 前缀 + A0 标记/零尾部),实际 {:02x?}",
                command
            ),
        ));
    }
    Ok(command[1])
}

/// 命令的应答判别(CLI 直连与守护进程共享句柄两条传输共用,只有这一份):
/// 分块写序列帧按**写应答族** `{234,231,51}` 匹配,其余命令按字面回显
/// 匹配;普通输入帧恒不匹配。
pub(crate) fn reply_matches(command: &[u8], frame: &[u8]) -> bool {
    match command_echo(frame) {
        Some(echo) if expects_write_ack(command) => is_write_ack_echo(echo),
        Some(echo) => echo == command[1],
        None => false,
    }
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
    /// 命令 → 应答流脚本队列:该命令发出时**队首一条流**才入队
    /// (设备的应答跟着命令走,每条命令一条流;同一命令连发多次时
    /// 按脚本顺序逐条供流,如 config list 的 8 次逐槽 blob 读)。
    reactions: std::collections::HashMap<
        u8,
        std::collections::VecDeque<std::collections::VecDeque<Vec<u8>>>,
    >,
}

impl FakeTransport {
    pub fn new() -> Self {
        Self::default()
    }

    /// 注入一条应答;`transact` 按注入顺序逐条取出。
    pub fn push_reply(&mut self, reply: Vec<u8>) {
        self.replies.push_back(reply);
    }

    /// 预设"命令 → 应答流":当 `transact` 写出第 2 字节等于 `cmd` 的
    /// 命令时,脚本队列的**队首一条流**整体进入应答队列。这是"一条
    /// 命令换一串应答"(blob parcel 流)的脚本形态——排空队列不会误伤
    /// 尚未触发的流,正如真机上排空丢不掉设备对将来命令的应答;同一
    /// 命令连发多次时按预设顺序逐条供流。
    pub fn react(&mut self, cmd: u8, replies: impl IntoIterator<Item = Vec<u8>>) {
        self.reactions
            .entry(cmd)
            .or_default()
            .push_back(replies.into_iter().collect());
    }

    /// 已写出的全部命令帧(断言用)。
    pub fn sent(&self) -> &[Vec<u8>] {
        &self.sent_frames
    }

    /// 命令字节命中脚本队列时,把队首一条应答流搬进应答队列。
    fn fire_reaction(&mut self, command: &[u8]) {
        if command.len() >= 2
            && let Some(mut stream) = self
                .reactions
                .get_mut(&command[1])
                .and_then(std::collections::VecDeque::pop_front)
        {
            self.replies.append(&mut stream);
        }
    }
}

impl CommandTransport for FakeTransport {
    fn transact(&mut self, command: &[u8]) -> io::Result<Vec<u8>> {
        validate_command_frame(command)?;
        self.sent_frames.push(command.to_vec());
        self.fire_reaction(command);
        while let Some(reply) = self.replies.pop_front() {
            if reply_matches(command, &reply) {
                return Ok(reply);
            }
        }
        Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "假传输层:应答已耗尽(设备静默)",
        ))
    }

    fn drain_pending(&mut self) {
        self.replies.clear();
    }

    fn wait_reply(&mut self, cmd: u8) -> io::Result<Vec<u8>> {
        // 与真实实现同语义:跳过回显不符的帧,取下一条对齐的应答
        while let Some(reply) = self.replies.pop_front() {
            if command_echo(&reply) == Some(cmd) {
                return Ok(reply);
            }
        }
        Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "假传输层:应答已耗尽(设备静默)",
        ))
    }

    fn send(&mut self, command: &[u8]) -> io::Result<()> {
        validate_command_frame(command)?;
        self.sent_frames.push(command.to_vec());
        Ok(())
    }

    fn transact_payload_echo(&mut self, command: &[u8], echo: &[u8]) -> io::Result<Vec<u8>> {
        validate_command_frame(command)?;
        self.sent_frames.push(command.to_vec());
        // react 的"命令 → 应答流"触发不分等待路径(与 transact 同款)
        self.fire_reaction(command);
        // 与真实传输同语义:跳过不匹配的帧,等到第一条 payload 回显匹配
        while let Some(reply) = self.replies.pop_front() {
            if is_payload_echo(&reply, echo) {
                return Ok(reply);
            }
        }
        Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "假传输层:没有 payload 回显匹配的应答(设备静默)",
        ))
    }
}

/// 静默设备的轮询间隔(每 2ms 试读一次非阻塞 fd)。
pub(crate) const READ_POLL: Duration = Duration::from_millis(2);
/// hidraw 单次 read 恰一份报文(输入帧 32 字节,64 字节缓冲足够)。
pub(crate) const READ_BUF_LEN: usize = 64;

/// 非阻塞 `HidDevice` 上的统一命令传输核心(CLI `HidrawTransport` 与守护进程
/// `SharedVendorTransport` 共用,只有这一份实现)。
pub(crate) struct NonBlockingIo<'a> {
    pub(crate) dev: &'a mut dyn crate::hid::HidDevice,
    pub(crate) timeout: Duration,
    pub(crate) poll: Duration,
}

impl NonBlockingIo<'_> {
    fn write_frame(&mut self, command: &[u8]) -> io::Result<()> {
        validate_command_frame(command)?;
        self.dev.write_all(command)?;
        self.dev.flush()
    }

    fn wait_for(&mut self, what: &str, matches: impl Fn(&[u8]) -> bool) -> io::Result<Vec<u8>> {
        let deadline = Instant::now() + self.timeout;
        let mut buf = [0u8; READ_BUF_LEN];
        loop {
            let now = Instant::now();
            if now >= deadline {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    format!("设备在 {:?} 内未应答({what})", self.timeout),
                ));
            }
            match self.dev.read(&mut buf) {
                Ok(0) => {
                    return Err(io::Error::new(
                        io::ErrorKind::NotConnected,
                        "设备输入流已关闭(手柄被拔出?)",
                    ));
                }
                Ok(n) => {
                    if matches(&buf[..n]) {
                        return Ok(buf[..n].to_vec());
                    }
                }
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                    let remaining = deadline.saturating_duration_since(Instant::now());
                    std::thread::sleep(self.poll.min(remaining));
                }
                Err(err) => return Err(err),
            }
        }
    }
}

impl CommandTransport for NonBlockingIo<'_> {
    fn transact(&mut self, command: &[u8]) -> io::Result<Vec<u8>> {
        self.write_frame(command)?;
        self.wait_for(&format!("命令 {:#04x}", command[1]), |frame| {
            reply_matches(command, frame)
        })
    }

    fn drain_pending(&mut self) {
        let mut buf = [0u8; READ_BUF_LEN];
        loop {
            match self.dev.read(&mut buf) {
                Ok(0) | Err(_) => return,
                Ok(_) => {}
            }
        }
    }

    fn wait_reply(&mut self, cmd: u8) -> io::Result<Vec<u8>> {
        self.wait_for(&format!("parcel 回显 {cmd:#04x}"), |frame| {
            command_echo(frame) == Some(cmd)
        })
    }

    fn send(&mut self, command: &[u8]) -> io::Result<()> {
        self.write_frame(command)
    }

    fn transact_payload_echo(&mut self, command: &[u8], echo: &[u8]) -> io::Result<Vec<u8>> {
        self.write_frame(command)?;
        self.wait_for(&format!("payload 回显 {echo:02x?}"), |frame| {
            is_payload_echo(frame, echo)
        })
    }
}

/// 真实实现:直连 hidraw 的非阻塞 vendor 命令通道(单一 fd 读写)。
///
/// 属主仲裁:`claim` 由调用方先行申请并随传输持有——同一时刻只有
/// 一个进程能对设备做命令事务(见 docs/arbitration.md)。
pub struct HidrawTransport {
    device: Box<dyn crate::hid::HidDevice>,
    /// 应答等待期限(默认 2s,参考实现超时)。
    timeout: Duration,
    /// 属主仲裁凭据:传输存续期间持有,Drop 即释放。
    _claim: DeviceClaim,
}

// 测试断言(unwrap_err/expect_err)需要 Debug;句柄内部不可打印。
impl std::fmt::Debug for HidrawTransport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HidrawTransport")
            .field("timeout", &self.timeout)
            .finish_non_exhaustive()
    }
}

impl HidrawTransport {
    /// 默认应答等待期限(参考实现 `read_device_info` 的 2.0 s)。
    pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(2);

    /// 发现 Apex 4 vendor 接口并以非阻塞模式打开命令通道。
    pub fn open(source: &dyn HidrawSource, claim: DeviceClaim) -> io::Result<Self> {
        let candidates = find_dinput_vendors(source);
        if candidates.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "未找到 Flydigi Apex 4(检查 USB 连接与 udev 权限)",
            ));
        }

        let mut perm_denied: Option<(std::path::PathBuf, io::Error)> = None;
        for node in candidates {
            match source.open_nonblocking(&node) {
                Ok(device) => {
                    return Ok(Self {
                        device,
                        timeout: Self::DEFAULT_TIMEOUT,
                        _claim: claim,
                    });
                }
                Err(err) if err.kind() == io::ErrorKind::PermissionDenied => {
                    if perm_denied.is_none() {
                        perm_denied = Some((node.dev_path, err));
                    }
                }
                Err(_) => continue,
            }
        }

        if let Some((dev_path, err)) = perm_denied {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!(
                    "无权打开 Apex 4 vendor 接口 {} (请检查 udev 规则 72-lfd-stationd.rules): {err}",
                    dev_path.display()
                ),
            ));
        }

        Err(io::Error::new(
            io::ErrorKind::NotFound,
            "Apex 4 vendor 接口无法打开(可能刚被拔出或无权限)",
        ))
    }

    /// 覆盖应答等待期限(测试注入用)。
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    fn io(&mut self) -> NonBlockingIo<'_> {
        NonBlockingIo {
            dev: self.device.as_mut(),
            timeout: self.timeout,
            poll: READ_POLL,
        }
    }
}

impl CommandTransport for HidrawTransport {
    fn transact(&mut self, command: &[u8]) -> io::Result<Vec<u8>> {
        self.io().transact(command)
    }

    fn send(&mut self, command: &[u8]) -> io::Result<()> {
        self.io().send(command)
    }

    fn transact_payload_echo(&mut self, command: &[u8], echo: &[u8]) -> io::Result<Vec<u8>> {
        self.io().transact_payload_echo(command, echo)
    }

    fn drain_pending(&mut self) {
        self.io().drain_pending();
    }

    fn wait_reply(&mut self, cmd: u8) -> io::Result<Vec<u8>> {
        self.io().wait_reply(cmd)
    }
}
