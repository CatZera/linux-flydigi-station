//! LCD 上传编排(M4-4 工单 03):DInput → XInput → usbfs 逐帧上传 → 回切。
//!
//! 全序列(spec `.scratch/m4-lcd/spec.md` 与 mac protocol.md §1/§6):
//!
//! 1. **准备**:DInput 命令通道发 `05 ED`(fire-and-forget,设备随即
//!    重枚举)→ 轮询等 `045e:028e` 出现(超时给人话错误,设备应仍在
//!    DInput,可直接重试);
//! 2. **接管**:usbfs open → detach xpad → claim interface 0
//!    (switch-to-dinput.py 实机验证的路径);
//! 3. **逐帧**:`A5 D0` start → `A5 D1`×985(26 B/包,每包等应答,
//!    ret=1 重发同一包)→ `A5 D2` end;全部帧后 `A5 D3` EndAll(固件以
//!    **D2** 应答,quirk);
//! 4. **回切**:发 `A5 17` → 设备重枚举为 `04b4:2412` → 中继监督者
//!    下一拍自动重新接入(自恢复,无需编排干预),这里只确认回归。
//!
//! **砖路禁令**:DInput 版屏幕 start(`05 A5 D0 …`)会把固件锁进上传
//!    模式并 NAK 一切 HID OUT(恢复=拔电)——本模块只经 usbfs 发 XInput
//!    形态(`A5 D0…`),DInput 通道只发 `05 ED`;守卫测试钉死全部出帧
//!    无此形态(tests/lcd_upload.rs)。
//!
//! **退回**:上传异常时 XInput 通道还在——尽力发 `A5 17` 切回 DInput
//!    并等回归;超时则状态置**需要拔插**(面板/CLI 文案明说),绝不停在
//!    "半上传"状态不管。
//!
//! 进度:帧 x/N、包 y/985 写进 [`UploadCell`],socket 侧轮询
//! `lcd_status` 拉取(简单可靠,无需事件订阅)。

use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use lfd_station_device::mode::switch_back_to_dinput;
use lfd_station_device::shared_device::{DEFAULT_REPLY_TIMEOUT, SharedVendor};
use lfd_station_device::transport::CommandTransport;
use lfd_station_device::usbfs::{UsbDevice, UsbFs, XINPUT_PID, XINPUT_VID};
use lfd_station_protocol::command::{CMD_SWITCH_MODE, encode_command_frame};
use lfd_station_protocol::ipc::LcdStatusPayload;
use lfd_station_protocol::xinput_screen::{
    DATA_CHUNK_LEN, GIF_TYPE_GIF, SCREEN_CMD_DATA, SCREEN_CMD_END, SCREEN_CMD_END_ALL,
    SCREEN_CMD_START, encode_screen_data, encode_screen_end, encode_screen_end_all,
    encode_screen_start, parse_screen_reply,
};
use lfd_station_screen::{Animation, FRAME_LEN};

/// 一帧的数据包数:25 604 B = 984×26 + 20(末包 FF 填充)。
pub const PACKETS_PER_FRAME: u32 = (FRAME_LEN as u32).div_ceil(DATA_CHUNK_LEN as u32);

/// 上传节奏参数(等待轮数 × 间隔 = 总等待时长;测试注入零间隔 +
/// 小轮数,全确定性,不需要时钟)。
#[derive(Debug, Clone)]
pub struct UploadConfig {
    /// 两次枚举轮询之间的睡眠时长。
    pub poll_interval: Duration,
    /// `05 ED` 后等 `045e:028e` 出现的轮询次数。
    pub xinput_wait_polls: u32,
    /// `A5 17` 后等 `04b4:2412` 回归的轮询次数。
    pub dinput_wait_polls: u32,
    /// 单条命令的应答**总**期限(写出起计,重发重置):期间跳过无关
    /// 输入报文继续等,到期上抛人话错误(工单 03 W2:修复 ep1 输入流
    /// 淹没应答时的无限等待)。
    pub reply_timeout: Duration,
    /// `End` (`A5 D2`,触发写 Flash) 与 `EndAll` (`A5 D3`) 的应答期限。
    pub end_reply_timeout: Duration,
    /// 收到 `EndAll` 应答后留给屏幕 MCU 提交再发 `A5 17` 的缓冲时间。
    pub post_end_all_delay: Duration,
    /// 单步超时无应答时的重发次数上限(增强抗丢包能力)。
    pub timeout_retries: u32,
    /// 发送 `EndAll` (`A5 D3`) 之前是否短窗口排空 `End` (`A5 D2`) 残留的重复回显。
    pub drain_before_end_all: bool,
    /// 同一包连续 ret=1 重发的上限(超过判设备异常,防固件死循环)。
    pub resend_limit: u32,
}

impl Default for UploadConfig {
    fn default() -> Self {
        Self {
            poll_interval: Duration::from_millis(200),
            xinput_wait_polls: 50, // 10 s:重枚举足够
            dinput_wait_polls: 50, // 10 s
            reply_timeout: Duration::from_secs(2),
            end_reply_timeout: Duration::from_secs(20),
            post_end_all_delay: Duration::from_millis(150),
            timeout_retries: 3,
            drain_before_end_all: true,
            resend_limit: 32,
        }
    }
}

/// 上传生命周期相位(lcd_status 的 `state` 字段)。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UploadPhase {
    /// 无上传(从未开始或已终结)。
    Idle,
    /// 已发 05 ED,等 XInput 枚举与 usbfs 接管。
    Switching,
    /// 逐帧 985 包循环(含 EndAll)。
    Uploading,
    /// 已发 A5 17,等 DInput 重枚举回归。
    SwitchingBack,
    /// 全部成功。
    Done,
    /// 失败,但已安全切回 DInput(可直接重试)。
    Failed,
    /// 失败且退回超时:设备留在 XInput 模式,需要拔插。
    NeedsReplug,
}

impl UploadPhase {
    /// lcd_status 的字符串形态(字段只增不删,取值亦然)。
    pub fn as_str(&self) -> &'static str {
        match self {
            UploadPhase::Idle => "idle",
            UploadPhase::Switching => "switching",
            UploadPhase::Uploading => "uploading",
            UploadPhase::SwitchingBack => "switching_back",
            UploadPhase::Done => "done",
            UploadPhase::Failed => "failed",
            UploadPhase::NeedsReplug => "needs_replug",
        }
    }

    /// 是否有上传正在进行(占着 XInput 通道)。
    pub fn is_active(&self) -> bool {
        matches!(
            self,
            UploadPhase::Switching | UploadPhase::Uploading | UploadPhase::SwitchingBack
        )
    }
}

/// 一份进度快照(lcd_status 的负载)。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UploadSnapshot {
    pub phase: UploadPhase,
    /// 当前帧(1-based;0 = 尚未开始帧循环)。
    pub frame: u32,
    /// 帧总数(N;0 = idle)。
    pub frames_total: u32,
    /// 当前帧内已送达的数据包(1-based;0 = 帧还没发第一包)。
    pub packet: u32,
    /// 每帧数据包数(985;0 = idle)。
    pub packets_total: u32,
    /// 帧内当前正在等待应答的步骤(工单 03 W2:卡住时连同帧/包如实
    /// 上报)——`start`/`data`/`end`/`end_all`;帧循环外为 `idle`。
    /// 终态保留最后一步(失败即卡住的那步)。
    pub step: &'static str,
    /// 终态错误(人话;Done/Idle 为 `None`)。
    pub error: Option<String>,
}

impl Default for UploadSnapshot {
    /// 中性起点:从未上传(idle、零进度)。
    fn default() -> Self {
        Self {
            phase: UploadPhase::Idle,
            frame: 0,
            frames_total: 0,
            packet: 0,
            packets_total: 0,
            step: "idle",
            error: None,
        }
    }
}

/// 进度宿主:上传线程写,socket 读(lcd_status);取消旗标由 socket 线程
/// 置位、上传线程在应答等待循环里逐条报文检查(工单 03 W2 的 lcd_cancel)。
#[derive(Default)]
pub struct UploadCell {
    state: Mutex<UploadSnapshot>,
    cancel: AtomicBool,
}

impl UploadCell {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// 当前快照。
    pub fn snapshot(&self) -> UploadSnapshot {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    /// 请求取消进行中的上传(幂等):置位后上传线程在下一个检查点中止
    /// 并走既有退回;无上传在跑时置位无害(旗标随下次 begin 清零)。
    pub fn request_cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    /// 取消旗标是否置位(上传线程的检查点读)。
    pub fn cancel_requested(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    fn update(&self, mutate: impl FnOnce(&mut UploadSnapshot)) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        mutate(&mut state);
    }

    /// 原子抢占上传槽位:若当前未在上传中,立即置为 `Switching` 并清取消旗标,
    /// 闭合"检查→spawn"之间的 TOCTOU 竞态。
    pub fn try_begin(&self) -> Result<(), String> {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if state.phase.is_active() {
            return Err("已有 LCD 上传进行中;用 lcd_status 查询进度".to_string());
        }
        self.cancel.store(false, Ordering::Relaxed);
        *state = UploadSnapshot {
            phase: UploadPhase::Switching,
            frame: 0,
            frames_total: 0,
            packet: 0,
            packets_total: PACKETS_PER_FRAME,
            step: "idle",
            error: None,
        };
        Ok(())
    }

    /// 上传开始(进入 Switching):进度归零、清掉上次上传残留的取消旗标。
    fn begin(&self, frames_total: u32) {
        self.cancel.store(false, Ordering::Relaxed);
        self.update(|s| {
            *s = UploadSnapshot {
                phase: UploadPhase::Switching,
                frame: 0,
                frames_total,
                packet: 0,
                packets_total: PACKETS_PER_FRAME,
                step: "idle",
                error: None,
            };
        });
    }

    /// 进入帧循环的第 `frame` 帧(接下来等该帧的 start 应答)。
    fn frame_started(&self, frame: u32) {
        self.update(|s| {
            s.phase = UploadPhase::Uploading;
            s.frame = frame;
            s.packet = 0;
            s.step = "start";
        });
    }

    /// 帧内等待的步骤推进(data/end/end_all;工单 03 W2 的逐包如实上报)。
    fn step(&self, step: &'static str) {
        self.update(|s| s.step = step);
    }

    /// 第 `packet` 包已送达。
    fn packet_done(&self, packet: u32) {
        self.update(|s| s.packet = packet);
    }

    /// 进入回切等待。
    fn switching_back(&self) {
        self.update(|s| s.phase = UploadPhase::SwitchingBack);
    }

    /// 终态落笔。
    fn finish(&self, phase: UploadPhase, error: Option<String>) {
        self.update(|s| {
            s.phase = phase;
            s.error = error;
        });
    }
}

/// 上传失败的完整面貌:人话错误 + 设备是否需要拔插。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LcdUploadError {
    pub message: String,
    /// true = 退回失败,设备留在 XInput 模式,请拔插后重试。
    pub needs_replug: bool,
}

/// ep1 原始报文的 hex dump 诊断开关(工单 03 W2):环境变量
/// `LFD_LCD_DUMP_EP1=<N>` 开启,把一次上传从 ep1 读到的**前 N 条**报文
/// 逐条格式化后由 [`write_and_wait`] 直接打到 stderr(daemon 的 stderr
/// 进 journal),供实机对照 §2 框架
/// (64B 输入报文,r[14]=5A r[15]=A5 才是 screen 应答)。
///
/// 默认(未设/非法值)额度为 0:[`Ep1Dump::record`] 一次整数比较即返
/// 回,无格式化开销。
#[derive(Debug)]
pub struct Ep1Dump {
    remaining: usize,
    seq: usize,
}

impl Ep1Dump {
    /// 生产构造:读环境变量 `LFD_LCD_DUMP_EP1`(解析见
    /// [`parse_ep1_dump_budget`])。
    pub fn from_env() -> Self {
        Self::with_budget(parse_ep1_dump_budget(
            std::env::var("LFD_LCD_DUMP_EP1").ok().as_deref(),
        ))
    }

    /// 注入额度(测试与显式构造用;0 = 关闭)。
    pub fn with_budget(budget: usize) -> Self {
        Self {
            remaining: budget,
            seq: 0,
        }
    }

    /// 记一条 ep1 报文:额度内返回格式化行(序号、长度、小写 hex;
    /// `r[14..16]` 命中 5A A5 时行尾追加 `<5a a5>` 标注),额度用尽
    /// 返回 `None`。
    pub fn record(&mut self, data: &[u8]) -> Option<String> {
        if self.remaining == 0 {
            return None;
        }
        self.remaining -= 1;
        let line = format_ep1_line(self.seq, data);
        self.seq += 1;
        Some(line)
    }
}

/// 解析 `LFD_LCD_DUMP_EP1` 的取值:合法非负整数原样返回,缺省、非法、
/// 负数一律 0(关闭)。
pub fn parse_ep1_dump_budget(value: Option<&str>) -> usize {
    value
        .and_then(|raw| raw.trim().parse::<usize>().ok())
        .unwrap_or(0)
}

/// 一条 dump 行:`[lcd-ep1 #<序号> <长度>B] <hex…>`(小写、空格分隔),
/// 报文 `r[14..16]` 为 5A A5 时行尾追加 `<5a a5>`(screen 应答标签)。
fn format_ep1_line(seq: usize, data: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut line = format!("[lcd-ep1 #{seq} {}B]", data.len());
    for byte in data {
        line.push(' ');
        line.push(HEX[(byte >> 4) as usize] as char);
        line.push(HEX[(byte & 0x0F) as usize] as char);
    }
    if data.len() >= 16 && data[14] == 0x5A && data[15] == 0xA5 {
        line.push_str(" <5a a5>");
    }
    line
}

/// 跑一次完整上传(阻塞;daemon 侧在后台线程里调用,进度写 `progress`)。
///
/// `send_switch` 只用来发那一条 `05 ED`——设计成一次性闭包正是为了
/// **锁一拍**纪律:daemon 的共享 DInput 句柄在命令期间持锁,若整个
/// 上传(分钟级)都握着它,中继主循环就读不到重枚举后的 ENODEV,会话
/// 不结束、状态不落 false。闭包让调用方在发送瞬间借锁、发完即还。
/// `usb` 是 usbfs 总线。返回 `Err` 时读 `message` 给用户,
/// `needs_replug` 决定文案是否要求拔插。
pub fn run_upload(
    send_switch: impl FnOnce(&[u8]) -> std::io::Result<()>,
    usb: &dyn UsbFs,
    anim: &Animation,
    config: &UploadConfig,
    progress: &UploadCell,
) -> Result<(), LcdUploadError> {
    let total = anim.frames.len();
    // 前置拒绝:start 帧的 N 是单字节,0 帧 / >255 帧是协议形态错误,
    // 不是设备问题——不碰任何通道(convert() 上限 35 帧,这里兜底)
    if total == 0 || total > u8::MAX as usize {
        let message = format!("动画帧数非法({total} 帧):需要 1..=255 帧");
        progress.finish(UploadPhase::Failed, Some(message.clone()));
        return Err(LcdUploadError {
            message,
            needs_replug: false,
        });
    }
    progress.begin(total as u32);

    // 1) 05 ED:切 XInput(fire-and-forget,0xED 不在回显集合)
    let switch_frame = encode_command_frame(CMD_SWITCH_MODE, &[]);
    if let Err(err) = send_switch(&switch_frame) {
        let message = format!("无法发送模式切换命令 05 ED(手柄可能已拔出):{err}");
        progress.finish(UploadPhase::Failed, Some(message.clone()));
        return Err(LcdUploadError {
            message,
            needs_replug: false,
        });
    }

    // 2) 等 045e:028e 枚举
    if let Err(err) = wait_present(
        usb,
        XINPUT_VID,
        XINPUT_PID,
        config.xinput_wait_polls,
        config.poll_interval,
    ) {
        // 05 ED 未生效:设备大概率仍是 DInput,无 XInput 通道可退,
        // 直接报错让用户重试即可
        let message = format!("手柄未进入上传模式:{err}");
        progress.finish(UploadPhase::Failed, Some(message.clone()));
        return Err(LcdUploadError {
            message,
            needs_replug: false,
        });
    }

    // 3) usbfs 接管
    let mut device = match usb.claim_xinput() {
        Ok(device) => device,
        Err(err) => {
            let message = format!("无法接管 XInput 接口:{err}");
            return Err(recover_after_failure(None, usb, config, progress, message));
        }
    };

    // 4) 逐帧上传(ep1 诊断开关按环境变量一次性开局,贯穿整个上传)
    let mut ep1_dump = Ep1Dump::from_env();
    if let Err(err) = upload_frames(&mut *device, anim, config, progress, &mut ep1_dump) {
        let message = format!("屏幕上传失败:{err}");
        return Err(recover_after_failure(
            Some(device),
            usb,
            config,
            progress,
            message,
        ));
    }

    // 5) 回切 + 确认回归(中继由监督者自恢复)
    progress.switching_back();
    match switch_back_to_dinput(
        Some(device),
        usb,
        config.dinput_wait_polls,
        config.poll_interval,
    ) {
        Ok(()) => {
            progress.finish(UploadPhase::Done, None);
            Ok(())
        }
        Err(back_err) => {
            let message = format!(
                "上传已完成,但手柄未切回 DInput 模式({back_err}):请拔插一次手柄,\
                 上传内容已保存,无需重传"
            );
            progress.finish(UploadPhase::NeedsReplug, Some(message.clone()));
            Err(LcdUploadError {
                message,
                needs_replug: true,
            })
        }
    }
}

/// 轮询等 VID:PID 出现;每轮先探测后睡眠,末次睡眠后再探测一次,`polls` 轮用尽报人话超时。
fn wait_present(
    usb: &dyn UsbFs,
    vid: u16,
    pid: u16,
    polls: u32,
    interval: Duration,
) -> Result<(), String> {
    for _ in 0..polls {
        if usb.present(vid, pid) {
            return Ok(());
        }
        thread::sleep(interval);
    }
    if usb.present(vid, pid) {
        return Ok(());
    }
    Err(format!(
        "等待 USB 设备 {vid:04x}:{pid:04x} 超时({}×{interval:?})",
        polls.max(1)
    ))
}

/// 逐帧上传 + EndAll。进度按帧/包写 `progress`;ep1 读到的报文经
/// `ep1_dump` 记录(诊断开关,默认零开销)。
fn upload_frames(
    device: &mut dyn UsbDevice,
    anim: &Animation,
    config: &UploadConfig,
    progress: &UploadCell,
    ep1_dump: &mut Ep1Dump,
) -> Result<(), String> {
    let total = anim.frames.len() as u8;
    for (index, frame) in anim.frames.iter().enumerate() {
        let num = (index + 1) as u8; // §6:num = 1..=N
        progress.frame_started(num as u32);

        let start = encode_screen_start(GIF_TYPE_GIF, total, num, FRAME_LEN as u16);
        write_and_wait(
            device,
            &start,
            &[SCREEN_CMD_START],
            None,
            config.reply_timeout,
            config,
            progress,
            ep1_dump,
            &format!("第 {num}/{total} 帧 start"),
        )?;

        let mut offset = 0usize;
        let mut packet = 0u32;
        progress.step("data");
        while offset < frame.len() {
            let end = (offset + DATA_CHUNK_LEN).min(frame.len());
            let data = encode_screen_data(offset as u16, &frame[offset..end]);
            packet += 1;
            write_and_wait(
                device,
                &data,
                &[SCREEN_CMD_DATA],
                Some(offset as u16),
                config.reply_timeout,
                config,
                progress,
                ep1_dump,
                &format!("数据包 {packet}/{PACKETS_PER_FRAME}(offset {offset})"),
            )?;
            progress.packet_done(packet);
            offset = end;
        }

        let end_frame = encode_screen_end(num, FRAME_LEN as u16);
        progress.step("end");
        write_and_wait(
            device,
            &end_frame,
            &[SCREEN_CMD_END],
            None,
            config.end_reply_timeout,
            config,
            progress,
            ep1_dump,
            &format!("第 {num}/{total} 帧 end"),
        )?;
    }

    // 排空 End(A5 D2) 可能残留的重复回显帧,避免 EndAll 误吃上一帧的 D2。
    if config.drain_before_end_all {
        let drain_deadline = Instant::now() + Duration::from_millis(25);
        for _ in 0..4 {
            let remaining = drain_deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            match device.read_urb(remaining) {
                Ok(report) => {
                    if let Some(line) = ep1_dump.record(&report) {
                        eprintln!("{line}");
                    }
                    if parse_screen_reply(&report).is_none() {
                        break;
                    }
                }
                Err(err) if err.kind() == io::ErrorKind::TimedOut => break,
                Err(_) => break,
            }
        }
    }

    // EndAll:固件可能以 D2 或 D3 应答(§6 quirk)
    let end_all = encode_screen_end_all(total);
    progress.step("end_all");
    write_and_wait(
        device,
        &end_all,
        &[SCREEN_CMD_END, SCREEN_CMD_END_ALL],
        None,
        config.end_reply_timeout,
        config,
        progress,
        ep1_dump,
        "EndAll",
    )?;
    if !config.post_end_all_delay.is_zero() {
        thread::sleep(config.post_end_all_delay);
    }
    Ok(())
}

/// 发一帧、按 `expect_cmds` 与可选 `expected_offset` 等应答;
/// ret=1 重发同一帧(≤ resend_limit 次),单步超时按 `timeout_retries` 重发。
///
/// 等待有**总期限**(写出起 `step_timeout`,每次重发重置):期间读到
/// 的无关报文(普通输入报文、迟到的旧应答、offset 不匹配的重复 D1 回显)
/// 跳过继续等,但绝不超过期限。到点超出重试上限后上抛人话错误,
/// 点名步骤并指路 ep1 抓取开关。等待循环逐条报文检查取消旗标(`progress`),
/// 置位即中止上抛(错误由调用方走既有退回路径)。
#[allow(clippy::too_many_arguments)]
fn write_and_wait(
    device: &mut dyn UsbDevice,
    frame: &[u8],
    expect_cmds: &[u8],
    expected_offset: Option<u16>,
    step_timeout: Duration,
    config: &UploadConfig,
    progress: &UploadCell,
    ep1_dump: &mut Ep1Dump,
    what: &str,
) -> Result<(), String> {
    let mut resends = 0u32;
    let mut timeout_attempts = 0u32;
    loop {
        if progress.cancel_requested() {
            return Err(format!("{what}:已按用户请求取消"));
        }
        device
            .write_urb(frame)
            .map_err(|err| format!("{what} 写失败:{err}"))?;
        let deadline = Instant::now() + step_timeout;
        loop {
            if progress.cancel_requested() {
                return Err(format!("{what}:已按用户请求取消"));
            }
            // 总期限每圈核对:ep1 一直有数据(输入流)时单次 read 永不
            // 超时,期限只能在这里收敛
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                if timeout_attempts < config.timeout_retries {
                    timeout_attempts += 1;
                    break; // 超时重试同一帧(期限随重写重置)
                }
                return Err(format!(
                    "{what} 无应答:在 {} ms 内未等到(设备可能在推输入流\
                     但应答缺失;可设 LFD_LCD_DUMP_EP1=64 抓取 ep1 报文对照)",
                    step_timeout.as_millis()
                ));
            }
            let report = match device.read_urb(remaining) {
                Ok(report) => report,
                Err(err) if err.kind() == io::ErrorKind::TimedOut => {
                    // 假件零延迟报超时:退一拍让总期限推进,防忙转
                    thread::sleep(remaining.min(Duration::from_millis(1)));
                    continue;
                }
                Err(err) => return Err(format!("{what} 无应答({err})")),
            };
            if let Some(line) = ep1_dump.record(&report) {
                eprintln!("{line}");
            }
            let Some(reply) = parse_screen_reply(&report) else {
                continue; // 普通输入报文:跳过
            };
            if !expect_cmds.contains(&reply.cmd) {
                continue; // 迟到的旧应答:跳过
            }
            if reply.wants_resend() {
                resends += 1;
                if resends > config.resend_limit {
                    return Err(format!("{what}:设备连续 {resends} 次要求重发,判异常中止"));
                }
                break; // 重发同一帧(期限随重写重置)
            }
            if let Some(exp) = expected_offset
                && reply.size_or_offset != exp
            {
                continue; // 上一包的迟到/重复 D1 回显:跳过
            }
            return Ok(());
        }
    }
}

fn recover_after_failure(
    device: Option<Box<dyn UsbDevice>>,
    usb: &dyn UsbFs,
    config: &UploadConfig,
    progress: &UploadCell,
    message: String,
) -> LcdUploadError {
    progress.switching_back();
    match switch_back_to_dinput(device, usb, config.dinput_wait_polls, config.poll_interval) {
        Ok(()) => {
            let message = format!("{message};已自动切回 DInput,可直接重试上传");
            progress.finish(UploadPhase::Failed, Some(message.clone()));
            LcdUploadError {
                message,
                needs_replug: false,
            }
        }
        Err(back_err) => {
            let message = format!(
                "{message};切回 DInput 失败({back_err}):请拔插手柄后重试\
                 (设备留在 XInput 模式,重新插拔即可恢复,无需断电救砖)"
            );
            progress.finish(UploadPhase::NeedsReplug, Some(message.clone()));
            LcdUploadError {
                message,
                needs_replug: true,
            }
        }
    }
}

// ---------------------------------------------------------------------------
// 启动接缝:daemon IPC 线程 → 后台上传线程
// ---------------------------------------------------------------------------

impl UploadSnapshot {
    /// lcd_status 强类型负载。
    pub fn to_payload(&self) -> LcdStatusPayload {
        LcdStatusPayload {
            active: self.phase.is_active(),
            state: self.phase.as_str().to_string(),
            frame: self.frame,
            frames_total: self.frames_total,
            packet: self.packet,
            packets_total: self.packets_total,
            step: self.step.to_string(),
            error: self.error.clone(),
        }
    }

    /// lcd_status 响应负载(`serde_json::Value`)。
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::to_value(self.to_payload()).expect("LcdStatusPayload 必然可序列化")
    }
}

/// 上传启动器:socket 线程调 `launch` 立即返回,上传本体在实现自定的
/// 执行模型里跑(真实实现是后台线程;测试注入假件同步记录)。
pub trait UploadLauncher: Send + Sync {
    /// 启动一次上传;已在进行中、前置校验失败返回人话 `Err`。
    fn launch(&self, shared: Arc<SharedVendor>, animation: Animation) -> Result<(), String>;

    /// 请求取消进行中的上传(工单 03 W2 的 `lcd_cancel`):置旗标后
    /// 异步生效,上传线程在应答等待的检查点中止并走既有退回/复位
    /// 语义;无进行中上传返回人话 `Err`。
    fn cancel(&self) -> Result<(), String>;

    /// 当前进度(lcd_status 的负载来源)。
    fn snapshot(&self) -> UploadSnapshot;
}

/// 真实启动器:每次 `launch` 起一个后台线程跑 [`run_upload`],进度写
/// 自持的 [`UploadCell`](lcd_status 经 [`UploadLauncher::snapshot`] 读)。
pub struct ThreadedUploadLauncher {
    usb: Arc<dyn UsbFs>,
    config: UploadConfig,
    cell: Arc<UploadCell>,
}

impl ThreadedUploadLauncher {
    pub fn new(usb: Arc<dyn UsbFs>, config: UploadConfig) -> Arc<Self> {
        Arc::new(Self {
            usb,
            config,
            cell: UploadCell::new(),
        })
    }
}

impl UploadLauncher for ThreadedUploadLauncher {
    fn launch(&self, shared: Arc<SharedVendor>, animation: Animation) -> Result<(), String> {
        self.cell.try_begin()?;
        let usb = Arc::clone(&self.usb);
        let cell = Arc::clone(&self.cell);
        let config = self.config.clone();
        let spawned = thread::Builder::new()
            .name("lfd-stationd-lcd-upload".into())
            .spawn(move || {
                // 05 ED 经共享句柄发出:借锁一拍、发完即还(锁纪律见
                // run_upload 文档);此刻 DInput 会话若刚被拔线拆台,写
                // 失败由 run_upload 转成"手柄可能已拔出"的人话错误
                let send_switch = move |frame: &[u8]| -> std::io::Result<()> {
                    shared.transport(DEFAULT_REPLY_TIMEOUT).send(frame)
                };
                let _ = run_upload(send_switch, &*usb, &animation, &config, &cell);
            });
        if let Err(err) = spawned {
            let message = format!("上传线程无法启动:{err}");
            self.cell.finish(UploadPhase::Failed, Some(message.clone()));
            return Err(message);
        }
        Ok(())
    }

    fn cancel(&self) -> Result<(), String> {
        if !self.cell.snapshot().phase.is_active() {
            return Err("当前没有进行中的 LCD 上传".to_string());
        }
        self.cell.request_cancel();
        Ok(())
    }

    fn snapshot(&self) -> UploadSnapshot {
        self.cell.snapshot()
    }
}
