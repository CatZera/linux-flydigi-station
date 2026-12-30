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
//! 工单 03 W3:探测与切回机器(`PadMode`/`detect_mode`/`ModeWait`/
//! `run_mode_dinput`)下沉到 `lfd_stationd::mode`(daemon 的 socket
//! `mode` 命令族与 CLI 共用同一实现),这里按原路径再导出——既有
//! 调用方与测试不迁移。
//!
//! 测试接缝:探测走 `UsbFs` 假件(tests/mode.rs);**测试绝不向真设备
//! 发模式切换帧**。

use std::io;

use lfd_station_device::transport::CommandTransport;
use lfd_station_device::usbfs::UsbFs;
use lfd_station_protocol::command::{CMD_SWITCH_MODE, encode_command_frame};

// 下沉的机器本体(daemon socket 的 mode 命令族共用);CLI 既有 import
// 路径(lfd_stationctl::mode::*)原样可用
pub use lfd_station_device::mode::{ModeWait, PadMode, detect_mode, run_mode_dinput};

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
