//! 中继:vendor 输入流 → 虚拟 DualSense Edge。
//!
//! [`Relay`] 持有一个经 [`UhidBackend`](crate::uhid::UhidBackend) 创建的
//! 虚拟设备,把 vendor 接口 report 0x04 的基础输入(按钮/摇杆/线性扳机/
//! Home/背键)与六轴 IMU(校准链见 [`lfd_station_protocol::calibration`])实时映射
//! 进 DualSense 输入报文;同时应答内核 probe 期的 feature report 读取
//! (hid-playstation 靠它完成绑定),并把游戏输出报文里的 rumble 转发
//! 回物理手柄(工单 06)。

use std::io::{self, Write};
use std::time::Instant;

use lfd_station_protocol::calibration::{
    DsCalibration, ImuConfig, ds_calibration, pad_to_physical, physical_to_ds,
};
use lfd_station_protocol::command::{CMD_HAPTIC, encode_command_frame};
use lfd_station_protocol::dualsense::{
    self, DsInputState, product_id_dualsense_edge, sony_vendor_id,
};
use lfd_station_protocol::vendor_input::{VendorInput, decode_input, is_command_reply};

use crate::uhid::{UhidBackend, UhidDevice, UhidEvent, VirtualDeviceParams};

/// 虚拟设备名(evdev/SDL 里显示的身份自述)。
pub const DEVICE_NAME: &str = "Apex 4 (DualSense Edge)";

/// 一个中继会话:一台虚拟 DualSense Edge 对应一只物理 Apex 4。
pub struct Relay {
    device: Box<dyn UhidDevice>,
    state: DsInputState,
    /// IMU 换算配置(roll 符号等,工单 08 的配置档从这里进)。
    imu: ImuConfig,
    /// DS 侧换算因子——从本会话服务给内核的同一份 0x05 blob 推导,
    /// 中继的传感器 raw 与内核/SDL 读到的尺度才成对。
    ds_cal: DsCalibration,
    /// 单调时钟(µs),传感器时间戳与测试注入的边界。
    clock: Box<dyn FnMut() -> u64>,
    /// 时间戳零点:会话创建时的时钟读数。
    t0_us: u64,
    /// 最近一次转发给物理手柄的电平(会话起点按 `(0, 0)` 计:马达静止)。
    /// 只用于"同电平不重写",不做任何周期性重发。
    last_rumble: (u8, u8),
}

impl Relay {
    /// 创建虚拟 DualSense Edge(内核 hid-playstation 只凭 product id
    /// `0x0DF2` 认 Edge;描述符沿用普通 DualSense 的真机 289 字节)。
    ///
    /// 默认配置:真实单调时钟 + [`ImuConfig::default`](roll 符号 −1)。
    pub fn new(backend: &dyn UhidBackend) -> io::Result<Self> {
        let start = Instant::now();
        let clock = move || start.elapsed().as_micros() as u64;
        Self::with(backend, clock, ImuConfig::default())
    }

    /// 全注入构造(测试注入时钟;工单 08 的配置档载入后经此传入 IMU 配置)。
    pub fn with(
        backend: &dyn UhidBackend,
        clock: impl FnMut() -> u64 + 'static,
        imu: ImuConfig,
    ) -> io::Result<Self> {
        let params = VirtualDeviceParams {
            name: DEVICE_NAME.to_string(),
            vendor: sony_vendor_id(),
            product: product_id_dualsense_edge(),
            report_descriptor: dualsense::report_descriptor(),
        };
        let device = backend.create(&params)?;
        let mut clock = Box::new(clock);
        let t0_us = clock();
        Ok(Self {
            device,
            state: DsInputState::neutral(),
            imu,
            ds_cal: ds_calibration(),
            clock,
            t0_us,
            last_rumble: (0, 0),
        })
    }

    /// 喂一段从 vendor 接口读到的原始字节，并在已解码输入帧时回调 `on_input`。
    ///
    /// 非 0x04 输入帧与命令应答帧**安静跳过**(不触发 `on_input`)。
    pub fn handle_vendor_observed(
        &mut self,
        data: &[u8],
        on_input: &mut dyn FnMut(&VendorInput, &[u8; 32]),
    ) -> io::Result<()> {
        if is_command_reply(data) {
            return Ok(());
        }
        let Some(input) = decode_input(data) else {
            return Ok(());
        };
        if let Ok(raw) = <[u8; 32]>::try_from(&data[..32]) {
            on_input(&input, &raw);
        }
        // 传感器时间戳单位 ⅓ µs(内核把增量除以 3);零点=会话创建,
        // 留 0 会让 motion 设备看起来死了,因子错则积分量全错缩放。
        let elapsed_us = (self.clock)().wrapping_sub(self.t0_us);
        let timestamp = elapsed_us.wrapping_mul(3) as u32;
        apply_vendor_input(&input, &mut self.state, &self.imu, &self.ds_cal, timestamp);
        let report = self.state.pack();
        self.device.send_input(&report)
    }

    /// 喂一段从 vendor 接口读到的原始字节。
    ///
    /// 非 0x04 输入帧与命令应答帧**安静跳过**(上电初期手柄先应答命令、
    /// 数秒后才开始流式输入——那就是这两种帧的先后关系)。
    pub fn handle_vendor(&mut self, data: &[u8]) -> io::Result<()> {
        self.handle_vendor_observed(data, &mut |_, _| {})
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

    /// 排空一拍非阻塞 vendor 读:把当前可读的帧全部中继，并在每帧已解码输入时回调 `on_input`。
    ///
    /// 返回 `true` 表示会话应继续(读尽 = `WouldBlock`,1000 Hz 流的
    /// 常态);`false` 表示读端关闭(`Ok(0)`),会话结束;真实读错误
    /// (拔线后的 `ENODEV` 等)原样上抛由调用方结束会话。
    pub fn drain_vendor_observed(
        &mut self,
        reader: &mut dyn io::Read,
        on_input: &mut dyn FnMut(&VendorInput, &[u8; 32]),
    ) -> io::Result<bool> {
        let mut buf = [0u8; 64]; // hidraw 单次 read 恰一份报文,64 字节足够
        loop {
            match reader.read(&mut buf) {
                Ok(0) => return Ok(false),
                Ok(n) => self.handle_vendor_observed(&buf[..n], on_input)?,
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => return Ok(true),
                Err(err) => return Err(err),
            }
        }
    }

    /// 排空一拍非阻塞 vendor 读:把当前可读的帧全部中继。
    pub fn drain_vendor(&mut self, reader: &mut dyn io::Read) -> io::Result<bool> {
        self.drain_vendor_observed(reader, &mut |_, _| {})
    }
}

/// 把一帧 vendor 输入映射进 DualSense 状态。
///
/// 按钮:物理 Xbox 布局直译 PS 布局(A/B/X/Y → cross/circle/square/
/// triangle);L2/R2 数字位或模拟量非零都算按下(参考实现行为);
/// Home → PS(vendor 流 byte 8 bit 3,Consumer page,evdev 上读不到);
/// 背键 M1..M4 → Edge bits 4–7(见函数体,参考实现默认序)。
/// 摇杆:vendor 值 0..255、中心 0x7f;DualSense 中心 0x80——两半分别
/// 缩放让静止位精确落 0x80(参考实现 padin.stick 的实测教训:本 pad
/// 静止恰在范围中点下一格,单一线性映射会差半格,游戏里是慢性漂移)。
/// IMU:pad raw → 物理单位 → DS raw(校准常数与轴映射照抄参考实现,
/// 详 [`lfd_station_protocol::calibration`]),时间戳由调用方喂(⅓ µs)。
fn apply_vendor_input(
    input: &VendorInput,
    state: &mut DsInputState,
    imu: &ImuConfig,
    ds_cal: &DsCalibration,
    timestamp: u32,
) {
    use lfd_station_protocol::dualsense as ds;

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

    state.buttons0 = (u8::from(input.x) * ds::SQUARE)
        | (u8::from(input.a) * ds::CROSS)
        | (u8::from(input.b) * ds::CIRCLE)
        | (u8::from(input.y) * ds::TRIANGLE);
    state.buttons1 = (u8::from(input.lb) * ds::L1)
        | (u8::from(input.rb) * ds::R1)
        | (u8::from(input.l2_pressed || input.l2 > 0) * ds::L2)
        | (u8::from(input.r2_pressed || input.r2 > 0) * ds::R2)
        | (u8::from(input.select) * ds::CREATE)
        | (u8::from(input.start) * ds::OPTIONS)
        | (u8::from(input.l3) * ds::L3)
        | (u8::from(input.r3) * ds::R3);
    // Home 走 PS 位;背键 M1..M4(物理左→右)按参考实现默认序映射到
    // Edge 的 paddle-left, fn1, fn2, paddle-right(byte 10 的 bits 4–7),
    // Steam 里即四个可独立绑定的背键。"位序≠物理序"已在解码层解决
    //(vendor byte 7 的 bits 3,5,4,2 = M1..M4),这里只做物理序直译。
    let [m1, m2, m3, m4] = input.paddles;
    state.buttons2 = (u8::from(input.home) * ds::PS_HOME)
        | (u8::from(m1) * ds::EDGE_PADDLE_LEFT)
        | (u8::from(m2) * ds::EDGE_FN1)
        | (u8::from(m3) * ds::EDGE_FN2)
        | (u8::from(m4) * ds::EDGE_PADDLE_RIGHT);

    let raw = physical_to_ds(&pad_to_physical(input, imu), ds_cal);
    state.gyro = raw.gyro;
    state.accel = raw.accel;
    state.sensor_timestamp = timestamp;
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
