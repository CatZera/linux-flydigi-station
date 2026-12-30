//! USB 模式机器(M4-mode 工单 01 起家,工单 03 W3 自 CLI 下沉):手柄
//! USB 形态的探测与切回,CLI `lfd-stationctl mode` 与 daemon socket 的
//! `mode` 命令族共用同一实现。
//!
//! 手柄有两种 USB 形态,决定**别的机器**怎么看到它:
//!
//! - **DInput**(`04b4:2412`,四 HID 接口):本套件全功能形态——陀螺仪
//!   中继、背键、配置档/灯效/宏管理都在它上面;但只有装有本套件的
//!   机器认识它(他机无软件时不可见,即"他机不可见"场景的根源)。
//! - **XInput**(`045e:028e`,Xbox 360 pad 仿真):任何机器即插即用的
//!   通用手柄;无陀螺仪/背键/配置档,本套件功能全部不可用。
//!
//! 模式切换**不是屏幕上传**:不涉 `05 A5 D0` 砖路形态(那是 DInput 版
//! 屏幕 start,会锁固件;见 lcd_upload 模块文档),无砖路风险。
//!
//! 测试接缝:探测走 `UsbFs` 假件(CLI tests/mode.rs 与 daemon_ipc.rs);
//! **测试绝不向真设备发模式切换帧**。

use std::io;
use std::thread;
use std::time::Duration;

use lfd_station_protocol::ipc::ModeReportPayload;
use lfd_station_protocol::xinput_screen::{CMD_SWITCH_TO_DINPUT, encode_xinput_command};

use crate::usbfs::{DINPUT_PID, DINPUT_VID, UsbDevice, UsbFs, XINPUT_PID, XINPUT_VID};

/// 手柄当前的 USB 模式(sysfs VID:PID 探测的三种结果)。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PadMode {
    /// DInput(04b4:2412):本套件全功能形态。
    DInput,
    /// XInput(045e:028e):通用 Xbox 360 手柄。
    XInput,
    /// 两种 VID:PID 都不在总线:手柄未插或已拔出。
    Absent,
}

/// 枚举 sysfs 总线(`bus/usb/devices` 的 idVendor/idProduct)探测当前模式:
/// `04b4:2412` = DInput、`045e:028e` = XInput,都没有 = 不在位。
pub fn detect_mode(usb: &dyn UsbFs) -> PadMode {
    if usb.present(DINPUT_VID, DINPUT_PID) {
        PadMode::DInput
    } else if usb.present(XINPUT_VID, XINPUT_PID) {
        PadMode::XInput
    } else {
        PadMode::Absent
    }
}

/// `--wait <秒>` 换算的回归轮询参数(测试注入小轮数 + 零间隔,全确定性)。
#[derive(Debug, Clone)]
pub struct ModeWait {
    /// 等 DInput(04b4:2412)回归的轮询次数。
    pub polls: u32,
    /// 两次轮询之间的睡眠时长。
    pub poll_interval: Duration,
}

impl ModeWait {
    /// 按秒数换算生产档参数(200 ms 一拍;至少一轮)。
    pub fn from_seconds(seconds: u64) -> Self {
        Self {
            polls: u64::max(seconds * 1000 / 200, 1) as u32,
            poll_interval: Duration::from_millis(200),
        }
    }
}

/// 切回 DInput:对 `045e:028e` 经 usbfs 发一帧 `A5 17`。
///
/// 路径与 LCD 上传收尾同源(实机验证过的 `switch-to-dinput.py`):
/// open → detach xpad → claim interface 0 → 写 15 字节 `A5 17` 帧 →
/// 句柄即弃(release + close)。**发完即返回**,不阻塞等重枚举——
/// 守护进程监督者会在 04b4:2412 出现时自动接管;`wait` 给定时最多
/// 轮询等回归并如实汇报结果。
///
/// 前置分支:已是 DInput = 幂等提示;不在位 = 人话错误(都不发帧)。
pub fn run_mode_dinput(usb: &dyn UsbFs, wait: Option<ModeWait>) -> io::Result<String> {
    match detect_mode(usb) {
        PadMode::DInput => return Ok("手柄已是 DInput 模式(本套件全功能),无需切换".to_string()),
        PadMode::Absent => {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "手柄不在位:未发现 XInput(045e:028e)也未发现 DInput(04b4:2412),请检查 USB 连接",
            ));
        }
        PadMode::XInput => {}
    }

    let mut device = usb.claim_xinput()?;

    let frame = encode_xinput_command(CMD_SWITCH_TO_DINPUT, &[]);
    device.write_urb(&frame).map_err(|err| {
        io::Error::other(format!("发送切换命令 A5 17 失败(手柄可能已拔出):{err}"))
    })?;
    drop(device); // release + close(设备重枚举中,失败无声)

    let base = "已发送切换命令(A5 17):手柄将重枚举为本套件全功能形态(DInput 04b4:2412),守护进程会自动接管。";
    let Some(wait) = wait else {
        return Ok(base.to_string());
    };
    if poll_dinput_back(usb, &wait) {
        Ok(format!("{base}\n已确认手柄回归 DInput(04b4:2412)。"))
    } else {
        Ok(format!(
            "{base}\n{} 秒内未见 04b4:2412 回归:重枚举可能仍在进行,lfd-stationd 会在手柄出现时自动接管。",
            wait_seconds(&wait)
        ))
    }
}

/// 尽力退回 DInput(LCD 上传收尾与中途失败退回共用):持句柄时直接发
/// `A5 17`;没句柄时经 `claim_xinput` 重新接管后再发,随后轮询等
/// `04b4:2412` 回归。
pub fn switch_back_to_dinput(
    device: Option<Box<dyn UsbDevice>>,
    usb: &dyn UsbFs,
    polls: u32,
    poll_interval: Duration,
) -> Result<(), String> {
    let mut device = match device {
        Some(device) => device,
        None => usb
            .claim_xinput()
            .map_err(|err| format!("重新打开 XInput 接口失败:{err}"))?,
    };
    let frame = encode_xinput_command(CMD_SWITCH_TO_DINPUT, &[]);
    let written = device.write_urb(&frame);
    drop(device);
    if let Err(err) = written {
        return Err(format!("发送 A5 17 失败:{err}"));
    }
    for _ in 0..polls {
        if usb.present(DINPUT_VID, DINPUT_PID) {
            return Ok(());
        }
        thread::sleep(poll_interval);
    }
    if usb.present(DINPUT_VID, DINPUT_PID) {
        Ok(())
    } else {
        Err(format!(
            "等待 {DINPUT_VID:04x}:{DINPUT_PID:04x} 回归失败:等待超时({}×{poll_interval:?})",
            polls.max(1)
        ))
    }
}

/// 每轮先探测后睡眠,`polls` 轮内等 DInput 回归。
fn poll_dinput_back(usb: &dyn UsbFs, wait: &ModeWait) -> bool {
    for _ in 0..wait.polls {
        if usb.present(DINPUT_VID, DINPUT_PID) {
            return true;
        }
        thread::sleep(wait.poll_interval);
    }
    usb.present(DINPUT_VID, DINPUT_PID)
}

/// 等待总秒数(提示文案用,按轮数 × 间隔折算)。
fn wait_seconds(wait: &ModeWait) -> u64 {
    (wait.polls as u64 * wait.poll_interval.as_millis() as u64) / 1000
}

// ---------------------------------------------------------------------------
// mode 查询(工单 03 W3):三态 + "为什么不在位"的原因
// ---------------------------------------------------------------------------

/// mode 查询负载(daemon socket `mode` 命令的应答):USB 三态探测结合
/// lcd_status 的相位给出 mode/reason/hint/can_switch_back。
///
/// 判定顺序:USB 探测出 DInput 即"在位"(switching_back 收尾瞬间设备
/// 已回归,lcd 仍 active 也不改口);否则 lcd 上传进行中 → "上传中"
/// (面板不得给切回按钮,上传线程占着 XInput 通道);lcd 终态
/// needs_replug → "上传中断需重置"(daemon 的 A5 17 退回已失败过,
/// 提示拔插而不是再切);最后才按 USB 三态如实报 XInput/不在位。
pub fn mode_report(
    usb: &dyn UsbFs,
    upload_active: bool,
    upload_needs_replug: bool,
) -> ModeReportPayload {
    let mode = detect_mode(usb);
    let (reason, hint, can_switch_back) = match mode {
        PadMode::DInput => (
            "present",
            "手柄在 DInput 模式(04b4:2412,本套件全功能形态)",
            false,
        ),
        PadMode::XInput | PadMode::Absent => {
            if upload_active {
                (
                    "uploading",
                    "LCD 上传进行中:手柄暂时离线属正常,结束后中继自动恢复",
                    false,
                )
            } else if upload_needs_replug {
                (
                    "needs_replug",
                    "LCD 上传中断,手柄留在 XInput 模式:请拔插一次手柄恢复(无需断电)",
                    false,
                )
            } else {
                match mode {
                    PadMode::XInput => (
                        "xinput_mode",
                        "手柄在 XInput 模式(045e:028e,通用 Xbox 手柄,本套件功能不可用):可切回 DInput 恢复全功能",
                        true,
                    ),
                    PadMode::Absent => (
                        "absent",
                        "手柄不在位:未发现 DInput(04b4:2412)也未发现 XInput(045e:028e),请检查 USB 连接",
                        false,
                    ),
                    PadMode::DInput => unreachable!("DInput 已在前一分支返回"),
                }
            }
        }
    };
    ModeReportPayload {
        mode: mode_str(mode).to_string(),
        reason: reason.to_string(),
        hint: hint.to_string(),
        can_switch_back,
    }
}

/// mode 三态的字符串形态(负载 `mode` 字段;取值只增不改)。
fn mode_str(mode: PadMode) -> &'static str {
    match mode {
        PadMode::DInput => "dinput",
        PadMode::XInput => "xinput",
        PadMode::Absent => "absent",
    }
}
