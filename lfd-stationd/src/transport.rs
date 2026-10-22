//! 设备命令通道的传输层接缝(CLI 直连与守护进程共享句柄两条路共用)。
//!
//! DInput vendor 命令帧为 `05 <cmd>` + 零填充至 12 字节,应答在输入流
//! byte 15 命令回显处对齐(PROTOCOL.md 命令通道章节)。本 trait 只约定
//! "发一条命令帧、收应答字节"的系统边界;全部子命令(info/led/config
//! 等)面向它编写,测试注入 [`FakeTransport`] 断言写出的命令字节与
//! 解析后的输出。真实实现 [`HidrawTransport`] 直连 hidraw(CLI 路径),
//! 并遵守属主仲裁(`crate::arbitration` 与 docs/arbitration.md);
//! 守护进程对中继句柄的分时复用传输见 ipc 模块的同名适配。

use std::io::{self, Read, Write};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use crate::arbitration::DeviceClaim;
use crate::discovery::discover;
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
    let valid = command[0] == CMD_REPORT_ID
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
        self.sent_frames.push(command.to_vec());
        self.fire_reaction(command);
        self.replies
            .pop_front()
            .ok_or_else(|| io::Error::new(io::ErrorKind::TimedOut, "假传输层:应答已耗尽(设备静默)"))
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
        self.sent_frames.push(command.to_vec());
        Ok(())
    }

    fn transact_payload_echo(&mut self, command: &[u8], echo: &[u8]) -> io::Result<Vec<u8>> {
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

/// 真实实现:直连 hidraw 的 vendor 命令通道。
///
/// 打开形态(与内核 hidraw 语义一致):读侧与写侧各持一个对同一节点
/// 的独立打开——内核把每条输入 report 投递到每一个打开的文件,因此
/// 读线程在独立的句柄上阻塞扫流,命令写出走另一个句柄,互不阻塞。
/// 应答的甄别只有一条判据:输入帧 byte 15 的命令回显等于所发命令
/// (参考实现 `read_device_info`:O_RDWR、select 轮询至超时、
/// `data[15] == cmd` 才算应答)。
///
/// 属主仲裁:`claim` 由调用方先行申请并随传输持有——同一时刻只有
/// 一个进程能对设备做命令事务(见 docs/arbitration.md)。
pub struct HidrawTransport {
    /// 写侧句柄:只写不读。
    writer: Box<dyn crate::hid::HidDevice>,
    /// 读线程交付的原始帧(阻塞读、逐帧转交)。
    frames_rx: Receiver<Vec<u8>>,
    /// 应答等待期限(默认 2s,参考实现超时)。
    timeout: Duration,
    /// 属主仲裁凭据:传输存续期间持有,Drop 即释放。
    _claim: DeviceClaim,
}

/// 单次读入缓冲上限:输入帧 32 字节、应答同帧,64 字节与参考实现
/// 的 `os.read(fd, 64)` 一致。
const READ_BUF_LEN: usize = 64;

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

    /// 发现 Apex 4 vendor 接口并打开命令通道。
    ///
    /// `claim` 必须是调用方已申请成功的属主凭据(申请失败即"设备被
    /// 守护进程持有",调用方就该停止,不该走到这里)。手柄不在/无权限
    /// 时返回 [`io::ErrorKind::NotFound`]——安静降级由 CLI 入口负责。
    pub fn open(source: &dyn HidrawSource, claim: DeviceClaim) -> io::Result<Self> {
        let found = discover(source).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "未找到 Flydigi Apex 4(检查 USB 连接与 udev 权限)",
            )
        })?;
        // 读侧独立打开第二个句柄;失败(设备刚拔走)按未找到处理
        let reader = source.open(&found.node).map_err(|_| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "Apex 4 vendor 接口无法打开(可能刚被拔出或无权限)",
            )
        })?;

        let (frames_tx, frames_rx) = mpsc::channel::<Vec<u8>>();
        std::thread::Builder::new()
            .name("lfd-stationctl-hidraw-reader".into())
            .spawn(move || pump_frames(reader, frames_tx))
            .map_err(io::Error::other)?;

        Ok(Self {
            writer: found.device,
            frames_rx,
            timeout: Self::DEFAULT_TIMEOUT,
            _claim: claim,
        })
    }

    /// 覆盖应答等待期限(测试注入用)。
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }
}

/// 读线程主体:阻塞读、逐帧转交;读出错(设备拔出)或接收端关闭
/// 即退出。线程随传输对象的接收端一同消亡。
fn pump_frames(mut reader: Box<dyn crate::hid::HidDevice>, frames_tx: mpsc::Sender<Vec<u8>>) {
    let mut buf = [0u8; READ_BUF_LEN];
    loop {
        match reader.read(&mut buf) {
            Ok(0) => break, // EOF:设备已移除
            Ok(n) => {
                if frames_tx.send(buf[..n].to_vec()).is_err() {
                    break; // 传输已 Drop:没有人在等了
                }
            }
            Err(_) => break, // ENODEV 等:设备已拔出
        }
    }
}

impl CommandTransport for HidrawTransport {
    fn transact(&mut self, command: &[u8]) -> io::Result<Vec<u8>> {
        // 应答判据(写族按族、其余按字面回显)归一在 reply_matches,
        // 与守护进程共享句柄传输共用同一份,不从帧形状重新推导。
        let cmd = self.write_command(command)?;
        self.wait_for_reply(&format!("命令 {cmd:#04x}"), |frame| {
            reply_matches(command, frame)
        })
    }

    fn send(&mut self, command: &[u8]) -> io::Result<()> {
        self.write_command(command).map(|_| ())
    }

    fn transact_payload_echo(&mut self, command: &[u8], echo: &[u8]) -> io::Result<Vec<u8>> {
        self.write_command(command)?;
        self.wait_for_reply(&format!("payload 回显 {echo:02x?}"), |frame| {
            is_payload_echo(frame, echo)
        })
    }

    fn drain_pending(&mut self) {
        // 非阻塞排空读线程已交付的全部帧;此后到达的帧不受影响
        while self.frames_rx.try_recv().is_ok() {}
    }

    fn wait_reply(&mut self, cmd: u8) -> io::Result<Vec<u8>> {
        self.wait_for_reply(&format!("parcel 回显 {cmd:#04x}"), |frame| {
            command_echo(frame) == Some(cmd)
        })
    }
}

impl HidrawTransport {
    /// 校验并写出一条命令帧,返回命令字节。
    fn write_command(&mut self, command: &[u8]) -> io::Result<u8> {
        let cmd = validate_command_frame(command)?;
        self.writer.write_all(command)?;
        self.writer.flush()?;
        Ok(cmd)
    }

    /// 在应答期限内逐帧扫描输入流,直到某帧被 `matches` 判为应答;
    /// 其余帧(普通输入流、别的命令的应答)一律跳过。
    fn wait_for_reply(
        &mut self,
        what: &str,
        matches: impl Fn(&[u8]) -> bool,
    ) -> io::Result<Vec<u8>> {
        let deadline = Instant::now() + self.timeout;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    format!("设备在 {:?} 内未应答({what})", self.timeout),
                ));
            }
            let frame = self
                .frames_rx
                .recv_timeout(remaining)
                .map_err(|e| match e {
                    mpsc::RecvTimeoutError::Timeout => io::Error::new(
                        io::ErrorKind::TimedOut,
                        format!("设备在 {:?} 内未应答({what})", self.timeout),
                    ),
                    mpsc::RecvTimeoutError::Disconnected => {
                        io::Error::new(io::ErrorKind::NotConnected, "设备输入流已关闭(手柄被拔出?)")
                    }
                })?;
            if matches(&frame) {
                return Ok(frame);
            }
            // 普通输入帧或别的命令的应答:继续等
        }
    }
}
