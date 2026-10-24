//! `lfd-stationctl mode` 子命令(M4-mode 工单 01):USB 模式双向切换。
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
//! 测试接缝:探测走 `UsbFs` 假件(tests/mode.rs);**测试绝不向真设备
//! 发模式切换帧**。

use std::io;
use std::thread;
use std::time::Duration;

use lfd_station_protocol::command::{CMD_SWITCH_MODE, encode_command_frame};
use lfd_station_protocol::xinput_screen::{CMD_SWITCH_TO_DINPUT, encode_xinput_command};
use lfd_stationd::transport::CommandTransport;
use lfd_stationd::usbfs::{DINPUT_PID, DINPUT_VID, UsbFs, XINPUT_PID, XINPUT_VID};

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

/// `mode` 无参:当前模式一句话(人话语义 + 下一步提示)。
pub fn run_mode_show(usb: &dyn UsbFs) -> String {
    match detect_mode(usb) {
        PadMode::DInput =>
            "当前模式:DInput(04b4:2412)——本套件全功能:陀螺仪中继、背键、配置档/灯效/宏管理。\n要变成任何机器都认识的 Xbox 手柄:lfd-stationctl mode xinput"
                .to_string(),
        PadMode::XInput =>
            "当前模式:XInput(045e:028e)——通用 Xbox 手柄:任何机器即插即用,\n但无陀螺仪/背键/配置档(本套件功能不可用)。\n本机切回全功能:lfd-stationctl mode dinput"
                .to_string(),
        PadMode::Absent => {
            "手柄不在位:未发现 DInput(04b4:2412)也未发现 XInput(045e:028e),请检查 USB 连接"
                .to_string()
        }
    }
}

/// `mode xinput` 的前置探测:已是 XInput / 不在位时给一句人话,调用方
/// 就不必申请属主、不必打开命令通道(两种分支都不发任何帧)。
///
/// - `Ok(Some(提示))`:手柄已是 XInput,无需切换(幂等成功,非错误);
/// - `Err(人话)`:手柄不在位;
/// - `Ok(None)`:在 DInput,继续走 [`run_mode_xinput`] 的发送路径。
pub fn xinput_precheck(usb: &dyn UsbFs) -> Result<Option<String>, String> {
    match detect_mode(usb) {
        PadMode::XInput => Ok(Some(
            "手柄已是 XInput 模式(通用 Xbox 360 手柄),无需切换;要切回本套件全功能:lfd-stationctl mode dinput"
                .to_string(),
        )),
        PadMode::Absent => Err(
            "手柄不在位:未发现 DInput(04b4:2412)也未发现 XInput(045e:028e),请检查 USB 连接"
                .to_string(),
        ),
        PadMode::DInput => Ok(None),
    }
}

/// `mode xinput`:DInput 命令通道发一条 `05 ED`(fire-and-forget)。
///
/// 走 [`CommandTransport::send`] 只写不等回显——0xED 不在回显集合,
/// `transact` 只会白等超时(与 lcd_upload 的 05 ED 同一条纪律)。
/// 发出后设备 USB 重枚举为 Xbox 360 手柄,本命令随即退出。
pub fn run_mode_xinput(transport: &mut dyn CommandTransport) -> io::Result<String> {
    let frame = encode_command_frame(CMD_SWITCH_MODE, &[]);
    transport.send(&frame)?;
    Ok(
        "已发送切换命令(05 ED):手柄将重新枚举为 Xbox 360 手柄(通用手柄模式,他机即插即用)。\n本机切回:lfd-stationctl mode dinput(在其他机器上使用时,切回需插到装有本套件的机器)"
            .to_string(),
    )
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

/// `mode dinput`:对 `045e:028e` 经 usbfs 发一帧 `A5 17` 切回 DInput。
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

    let mut device = usb
        .open(XINPUT_VID, XINPUT_PID)
        .map_err(|err| io::Error::other(format!("打开 045e:028e 失败(手柄可能已拔出):{err}")))?;
    device.detach_kernel_driver().map_err(|err| {
        io::Error::other(format!(
            "detach 内核驱动 xpad 失败(需要 root/udev 权限):{err}"
        ))
    })?;
    device.claim_interface().map_err(|err| {
        io::Error::other(format!("声明 interface 0 失败(可能被其他程序占用):{err}"))
    })?;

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

/// `mode dinput` 的参数解析:`[]` = 不等待,`--wait <秒>` = 等回归,
/// 其余形态人话拒绝。返回等待秒数。
pub fn parse_mode_dinput_args(args: &[String]) -> Result<Option<u64>, String> {
    match args {
        [] => Ok(None),
        [flag, seconds] if flag == "--wait" => match seconds.parse::<u64>() {
            Ok(seconds) => Ok(Some(seconds)),
            Err(_) => Err(format!(
                "--wait 的秒数必须是正整数,实际 {seconds:?}(可用:--wait <秒>)"
            )),
        },
        [flag] if flag == "--wait" => {
            Err("--wait 需要一个秒数:--wait <秒>(如 --wait 10)".to_string())
        }
        other => Err(format!(
            "参数不对:{other:?}(可用:--wait <秒>,或不带参数直接切换)"
        )),
    }
}

/// `lfd-stationctl mode --help`:双模式语义、他机可见性、砖路无关。
pub fn mode_usage() -> String {
    "用法:lfd-stationctl mode [xinput|dinput [--wait 秒]]

USB 模式切换:手柄有两种 USB 形态,决定别的机器怎么看到它。

  mode             显示当前模式(只读 sysfs,不连设备)[安全]
  mode xinput      切成通用 Xbox 360 手柄(045e:028e):任何机器即插即用,
                   但无陀螺仪/背键/配置档——本套件功能全部不可用;
                   发出后手柄 USB 重枚举,期间短暂\"消失\"属正常 [安全]
  mode dinput [--wait 秒]
                   切回本套件全功能形态(04b4:2412):经 usbfs 发一帧
                   A5 17(detach xpad 需要 root/udev 权限,同 LCD 上传);
                   发完即退出,lfd-stationd 会在手柄回归时自动接管;
                   --wait 秒 = 轮询等回归并如实汇报(可选) [安全]

双模式语义:
  - DInput:陀螺仪中继、背键、配置档/灯效/宏管理全在本形态;但只有
    装有本套件的机器认识它——插到没有软件的他机不可见;
  - XInput:标准 Xbox 360 手柄,他机(Windows/游戏主机)即插即用;
  - 两方向切换都触发 USB 重枚举,手柄会断开重连一次,属正常现象;
  - 模式切换不是屏幕上传,不涉 05 A5 D0 砖路形态,无砖路风险。"
        .to_string()
}
