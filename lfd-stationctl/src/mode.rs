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

use lfd_station_protocol::command::{CMD_SWITCH_MODE, encode_command_frame};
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
        PadMode::DInput => format!(
            "当前模式:DInput(04b4:2412)——本套件全功能:陀螺仪中继、背键、配置档/灯效/宏管理。\n要变成任何机器都认识的 Xbox 手柄:lfd-stationctl mode xinput"
        ),
        PadMode::XInput => format!(
            "当前模式:XInput(045e:028e)——通用 Xbox 手柄:任何机器即插即用,\n但无陀螺仪/背键/配置档(本套件功能不可用)。\n本机切回全功能:lfd-stationctl mode dinput"
        ),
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
    Ok(format!(
        "已发送切换命令(05 ED):手柄将重新枚举为 Xbox 360 手柄(通用手柄模式,他机即插即用)。\n本机切回:lfd-stationctl mode dinput(在其他机器上使用时,切回需插到装有本套件的机器)"
    ))
}
