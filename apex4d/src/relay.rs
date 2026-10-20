//! 中继:vendor 输入流 → 虚拟 DualSense Edge。
//!
//! [`Relay`] 持有一个经 [`UhidBackend`](crate::uhid::UhidBackend) 创建的
//! 虚拟设备,把 vendor 接口 report 0x04 的基础输入(按钮/摇杆/线性扳机/
//! Home)实时映射进 DualSense 输入报文;同时应答内核 probe 期的
//! feature report 读取(hid-playstation 靠它完成绑定)。
//! IMU 校准中继是工单 04、背键 P1–P4 是工单 05、rumble 转发是工单 06,
//! 都在这条管线上续。

use std::io::{self, Write};

use apex4_protocol::command::{CMD_HAPTIC, encode_command_frame};
use apex4_protocol::dualsense::{self, DsInputState, product_id_dualsense_edge, sony_vendor_id};
use apex4_protocol::vendor_input::{decode_input, is_command_reply};

use crate::uhid::{UhidBackend, UhidDevice, UhidEvent, VirtualDeviceParams};

/// 虚拟设备名(evdev/SDL 里显示的身份自述)。
pub const DEVICE_NAME: &str = "Apex 4 (DualSense Edge)";

/// 一个中继会话:一台虚拟 DualSense Edge 对应一只物理 Apex 4。
pub struct Relay {
    device: Box<dyn UhidDevice>,
    state: DsInputState,
    /// 最近一次转发给物理手柄的电平(会话起点按 `(0, 0)` 计:马达静止)。
    /// 只用于"同电平不重写",不做任何周期性重发。
    last_rumble: (u8, u8),
}

impl Relay {
    /// 创建虚拟 DualSense Edge(内核 hid-playstation 只凭 product id
    /// `0x0DF2` 认 Edge;描述符沿用普通 DualSense 的真机 289 字节)。
    pub fn new(backend: &dyn UhidBackend) -> io::Result<Self> {
        let params = VirtualDeviceParams {
            name: DEVICE_NAME.to_string(),
            vendor: sony_vendor_id(),
            product: product_id_dualsense_edge(),
            report_descriptor: dualsense::report_descriptor(),
        };
        let device = backend.create(&params)?;
        Ok(Self {
            device,
            state: DsInputState::neutral(),
            last_rumble: (0, 0),
        })
    }

    /// 喂一段从 vendor 接口读到的原始字节。
    ///
    /// 非 0x04 输入帧与命令应答帧**安静跳过**(上电初期手柄先应答命令、
    /// 数秒后才开始流式输入——那就是这两种帧的先后关系)。
    pub fn handle_vendor(&mut self, data: &[u8]) -> io::Result<()> {
        if is_command_reply(data) {
            return Ok(());
        }
        let Some(input) = decode_input(data) else {
            return Ok(());
        };
        apply_vendor_input(&input, &mut self.state);
        let report = self.state.pack();
        self.device.send_input(&report)
    }

    /// 泵一遍 uhid 事件:应答内核的 feature report 读取,消费游戏写来的
    /// 输出报文(rumble 转发)。
    ///
    /// `UHID_GET_REPORT` 必须应答否则读方永久阻塞;应答字节来自
    /// 协议侧应答表(report id 恰好前缀一次、长度精确),未存储的
    /// report number 以 `-EINVAL` 拒绝。`UHID_OUTPUT`(震动)按工单 06
    /// 转发到物理手柄的 vendor 写半边(`05 0F <L> <R>`)。
    pub fn pump_uhid(&mut self, vendor: &mut dyn Write) -> io::Result<()> {
        loop {
            match self.device.read_event()? {
                Some(UhidEvent::GetReport { id, rnum, .. }) => {
                    match dualsense::served_feature_report(rnum) {
                        Some(data) => self.device.get_report_reply(id, 0, &data)?,
                        None => self.device.get_report_reply(id, 0xFFFF, &[])?,
                    }
                }
                Some(UhidEvent::SetReport { id, .. }) => {
                    self.device.set_report_reply(id, 0)?;
                }
                Some(UhidEvent::Output { data, .. }) => self.forward_rumble(&data, vendor)?,
                Some(_) => {} // START/STOP/OPEN/CLOSE(工单 07)
                None => return Ok(()),
            }
        }
    }

    /// 一份虚拟 DS 输出报文 → 物理手柄震动命令(每份只转发一次)。
    ///
    /// 有有效位的报告取双马达电平;无有效位但双马达为零的 Steam 式
    /// 停止报文转成 `(0, 0)` 停止;其余(截断/无关/只带其他有效位)对
    /// rumble 而言无信息,不写。**不做周期重发、不做 watchdog**:设备
    /// 保持电平直到被告知,重发循环会让一次漏掉的停止变成活得比游戏
    /// 久的震动,而看门狗会把内核只发一次的合法长效果拦腰砍断
    /// (两条都是参考实现的实测教训)。
    fn forward_rumble(&mut self, data: &[u8], vendor: &mut dyn Write) -> io::Result<()> {
        let rumble = dualsense::parse_rumble(data)
            .or_else(|| dualsense::is_rumble_stop(data).then_some((0, 0)));
        if let Some(level) = rumble {
            if level == self.last_rumble {
                return Ok(()); // 同电平不重写:设备自己保持
            }
            self.last_rumble = level;
            let frame = encode_command_frame(CMD_HAPTIC, &[level.0, level.1]);
            vendor.write_all(&frame)?;
        }
        Ok(())
    }

    /// 确保物理手柄马达停止:无条件写一帧 `05 0F 00 00` 并把电平记忆
    /// 复位为 `(0, 0)`。
    ///
    /// 会话结束(拔线、开关机、SIGTERM)时调用——手柄会保持最后收到的
    /// 电平,没有这一帧震动就活得比会话久(参考实现 finally 里的
    /// zero_rumble)。无条件写:电平记忆只反映"我们发过什么",不保证
    /// 设备真实状态。记忆随之复位,这样手柄回来后游戏重新请求同一电平
    /// 不会被去重吞掉。写入失败(设备已走)由调用方吞掉。
    pub fn stop_rumble(&mut self, vendor: &mut dyn Write) -> io::Result<()> {
        let frame = encode_command_frame(CMD_HAPTIC, &[0, 0]);
        let result = vendor.write_all(&frame);
        self.last_rumble = (0, 0);
        result
    }

    /// 销毁虚拟设备(会话结束、设备拔除时调用)。
    pub fn destroy(&mut self) {
        let _ = self.device.destroy();
    }

    /// 排空一拍非阻塞 vendor 读:把当前可读的帧全部中继。
    ///
    /// 返回 `true` 表示会话应继续(读尽 = `WouldBlock`,1000 Hz 流的
    /// 常态);`false` 表示读端关闭(`Ok(0)`),会话结束;真实读错误
    /// (拔线后的 `ENODEV` 等)原样上抛由调用方结束会话。
    pub fn drain_vendor(&mut self, reader: &mut dyn io::Read) -> io::Result<bool> {
        let mut buf = [0u8; 64]; // hidraw 单次 read 恰一份报文,64 字节足够
        loop {
            match reader.read(&mut buf) {
                Ok(0) => return Ok(false),
                Ok(n) => self.handle_vendor(&buf[..n])?,
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => return Ok(true),
                Err(err) => return Err(err),
            }
        }
    }
}

/// 把一帧 vendor 输入映射进 DualSense 状态。
///
/// 按钮:物理 Xbox 布局直译 PS 布局(A/B/X/Y → cross/circle/square/
/// triangle);L2/R2 数字位或模拟量非零都算按下(参考实现行为);
/// Home → PS(vendor 流 byte 8 bit 3,Consumer page,evdev 上读不到)。
/// 摇杆:vendor 值 0..255、中心 0x7f;DualSense 中心 0x80——两半分别
/// 缩放让静止位精确落 0x80(参考实现 padin.stick 的实测教训:本 pad
/// 静止恰在范围中点下一格,单一线性映射会差半格,游戏里是慢性漂移)。
/// 背键与 IMU 字段归工单 04/05,此处保持不动。
fn apply_vendor_input(input: &apex4_protocol::vendor_input::VendorInput, state: &mut DsInputState) {
    use apex4_protocol::dualsense as ds;

    state.left = (
        recenter_axis(input.left_stick.0),
        recenter_axis(input.left_stick.1),
    );
    state.right = (
        recenter_axis(input.right_stick.0),
        recenter_axis(input.right_stick.1),
    );
    state.l2 = input.l2;
    state.r2 = input.r2;

    let hat_x = input.dpad_right as i32 - input.dpad_left as i32;
    let hat_y = input.dpad_down as i32 - input.dpad_up as i32;
    state.hat = ds::hat_from_dpad(hat_x, hat_y);

    state.buttons0 = u8::from(input.x) * ds::SQUARE
        | u8::from(input.a) * ds::CROSS
        | u8::from(input.b) * ds::CIRCLE
        | u8::from(input.y) * ds::TRIANGLE;
    state.buttons1 = u8::from(input.lb) * ds::L1
        | u8::from(input.rb) * ds::R1
        | u8::from(input.l2_pressed || input.l2 > 0) * ds::L2
        | u8::from(input.r2_pressed || input.r2 > 0) * ds::R2
        | u8::from(input.select) * ds::CREATE
        | u8::from(input.start) * ds::OPTIONS
        | u8::from(input.l3) * ds::L3
        | u8::from(input.r3) * ds::R3;
    // Home 走 PS 位;背键 M1..M4 → Edge bits 是工单 05
    state.buttons2 = u8::from(input.home) * ds::PS_HOME;
}

/// vendor 摇杆值(0..255、静止 0x7f)重定中心到 DualSense 的 0x80:
/// 上半 `128 + (v-127)*127/128`、下半 `128 - (127-v)*128/127`,
/// 0 与 255 端点保持,127 → 128 精确居中。
fn recenter_axis(value: u8) -> u8 {
    let v = value as f64;
    let out = if value >= 0x7F {
        128.0 + (v - 127.0) * 127.0 / 128.0
    } else {
        128.0 - (127.0 - v) * 128.0 / 127.0
    };
    out.round().clamp(0.0, 255.0) as u8
}
