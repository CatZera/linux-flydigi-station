//! 中继管线接缝测试(spec Testing Decisions #2):
//! 注入合成 vendor 报文 → 断言发出的虚拟 DS 输入报文与 feature 应答。

mod common;

use apex4_protocol::calibration::ImuConfig;
use apex4_protocol::dualsense::report_descriptor;
use apex4d::relay::Relay;
use common::FakeUhidBackend;

/// 合成一帧 vendor 输入(与 protocol 侧金样本同一布局)。
fn vendor_frame() -> [u8; 32] {
    let mut f = [0u8; 32];
    f[0] = 0x04;
    f[7] = 0x0C; // M1 + M4(位序≠物理序:bits 3,2)
    f[8] = 0x08; // Home
    f[9] = 0x11; // Up + A
    f[10] = 0xA5; // Y + LB + R2(数字) + R3
    f[15] = 0x20;
    f[16] = 0x03;
    f[17] = 0x40; // 右摇杆 X = 64
    f[18] = 0x34;
    f[19] = 0xC0; // 右摇杆 Y = 192
    f[20] = 0xF1;
    f[21] = 0x7F; // 左摇杆 X = 127(中心)
    f[22] = 0x60; // 左摇杆 Y = 96
    f[23] = 0x7F; // L2 = 127
    f[24] = 0x00; // R2 = 0
    f
}

#[test]
fn creates_a_dualsense_edge_with_the_real_descriptor() {
    let backend = FakeUhidBackend::default();
    let relay = Relay::new(&backend).expect("假后端创建应成功");
    drop(relay);

    let records = backend.records.lock().unwrap();
    let creates = &records.creates;
    assert_eq!(creates.len(), 1, "Relay 启动即创建虚拟设备");
    let params = &creates[0];
    // hid-playstation 只凭 product id 0x0DF2 认 Edge;
    // 描述符沿用普通 DualSense 的 289 字节真机描述符
    assert_eq!(params.product, 0x0DF2);
    assert_eq!(params.vendor, 0x054C);
    assert_eq!(params.report_descriptor, report_descriptor());
    assert!(
        params.name.contains("DualSense Edge"),
        "名字自述身份:{}",
        params.name
    );
}

// ---------------------------------------------------------------------------
// feature report 应答 golden(内核 probe 契约:带 id 前缀、精确长度)
// ---------------------------------------------------------------------------

use apex4d::uhid::UhidEvent;

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

#[test]
fn answers_kernel_get_report_with_exact_golden_bytes() {
    let backend = FakeUhidBackend::default();
    let mut relay = Relay::new(&backend).unwrap();

    // hid-playstation probe 期读三表;0x09 配对信息 20 字节(含 id)
    backend.push_event(UhidEvent::GetReport {
        id: 5,
        rnum: 0x09,
        rtype: 0,
    });
    relay.pump_uhid(&mut std::io::sink()).unwrap();

    let records = backend.records.lock().unwrap();
    assert_eq!(records.get_replies.len(), 1);
    let (id, err, data) = &records.get_replies[0];
    assert_eq!((*id, *err), (5, 0));
    let mut expected = vec![0x09];
    expected.extend_from_slice(&unhex("74e7d63a53350825001e00ee74d0bc00000000"));
    assert_eq!(data.len(), 20, "长度精确——差一字即 expected 20 got 19");
    assert_eq!(data, &expected);

    // 0x05 校准表:41 字节、id 前缀恰好一次、偏移字段全零(中性重写)
    drop(records);
    backend.push_event(UhidEvent::GetReport {
        id: 6,
        rnum: 0x05,
        rtype: 0,
    });
    relay.pump_uhid(&mut std::io::sink()).unwrap();
    let records = backend.records.lock().unwrap();
    let (id, err, data) = &records.get_replies[1];
    assert_eq!((*id, *err), (6, 0));
    assert_eq!(data.len(), 41);
    assert_eq!(data[0], 0x05, "report id 是第一个字节");
    assert_eq!(&data[1..7], &[0, 0, 0, 0, 0, 0], "校准偏移已归零");

    // 0x20 固件信息:65 字节
    drop(records);
    backend.push_event(UhidEvent::GetReport {
        id: 7,
        rnum: 0x20,
        rtype: 0,
    });
    relay.pump_uhid(&mut std::io::sink()).unwrap();
    let records = backend.records.lock().unwrap();
    let (_, err, data) = &records.get_replies[2];
    assert_eq!(*err, 0);
    assert_eq!(data.len(), 65);
    assert_eq!(data[0], 0x20);
}

#[test]
fn rejects_unknown_get_report_with_einval_and_acks_set_report() {
    let backend = FakeUhidBackend::default();
    let mut relay = Relay::new(&backend).unwrap();

    backend.push_event(UhidEvent::GetReport {
        id: 9,
        rnum: 0x99,
        rtype: 0,
    });
    backend.push_event(UhidEvent::SetReport {
        id: 11,
        rnum: 0x01,
        rtype: 1,
        data: vec![0x02, 0x40],
    });
    relay.pump_uhid(&mut std::io::sink()).unwrap();

    let records = backend.records.lock().unwrap();
    assert_eq!(
        records.get_replies,
        vec![(9, 0xFFFF, Vec::new())],
        "未知 rnum 回 -EINVAL、零数据"
    );
    assert_eq!(
        records.set_replies,
        vec![(11, 0)],
        "SET_REPORT 必须应答否则内核阻塞"
    );
}

// ---------------------------------------------------------------------------
// 中继管线 golden:合成 vendor 报文 → 断言发出的虚拟 DS 输入报文
// ---------------------------------------------------------------------------

#[test]
fn relays_vendor_frame_into_the_exact_ds_input_report() {
    let backend = FakeUhidBackend::default();
    // 时钟注入让时间戳确定:t0=0,第一帧 1s,第二帧 2s
    let mut relay = Relay::with(
        &backend,
        step_clock(vec![0, 1_000_000, 2_000_000]),
        ImuConfig::default(),
    )
    .unwrap();

    relay.handle_vendor(&vendor_frame()).unwrap();

    let records = backend.records.lock().unwrap();
    assert_eq!(records.inputs.len(), 1, "一帧输入 → 恰一份 DS 报文");

    let mut expected = [0u8; 64];
    expected[0] = 0x01;
    expected[1] = 0x80; // 左 X:vendor 0x7F 中心 → 精确 0x80
    expected[2] = 0x61; // 左 Y:vendor 0x60=96 → 下半缩放 97
    expected[3] = 0x41; // 右 X:vendor 0x40=64 → 65
    expected[4] = 0xC0; // 右 Y:vendor 0xC0=192 → 192
    expected[5] = 0x7F; // L2 模拟直传
    expected[6] = 0x00; // R2 模拟 0
    expected[7] = 0x00; // 首帧序号 0
    expected[8] = 0xA0; // hat=N(Up)+cross(A键)|triangle(Y键);本帧未按 X(square)
    expected[9] = 0x8D; // L1(LB)|L2(模拟>0)|R2(数字按下)|R3
    expected[10] = 0xC1; // PS(Home)| paddle-left(M1)| paddle-right(M4)
    // IMU(工单 04):gyro yaw raw −3788(低半 0x34、高半 0xF1)→
    // −1515.2 deg/s → DS −24782;pitch/roll raw 0 → DS 0;
    // accel raw (0,0,800) ≈ 平放,DS raw (−63, 8137, 1000)
    // (期望值由参考实现独立运行得出;布局 DS X←−padX、Y←padZ、Z←padY)
    expected[16..22].copy_from_slice(&[0x00, 0x00, 0x32, 0x9F, 0x00, 0x00]);
    expected[22..28].copy_from_slice(&[0xC1, 0xFF, 0xC9, 0x1F, 0xE8, 0x03]);
    // 时间戳 = (1_000_000 − 0) µs × 3 = 3_000_000(⅓ µs 单位)
    expected[28..32].copy_from_slice(&3_000_000u32.to_le_bytes());
    expected[33] = 0x80; // 触摸点无接触
    expected[37] = 0x80;
    expected[53] = 0x2A; // 电量满格
    expected[54] = 0x0C;
    assert_eq!(records.inputs[0], expected);

    // 下一帧序号 +1
    drop(records);
    relay.handle_vendor(&vendor_frame()).unwrap();
    assert_eq!(backend.records.lock().unwrap().inputs[1][7], 0x01);
}

// ---------------------------------------------------------------------------
// IMU 校准中继(工单 04):合成 vendor 报文 → DS 报文 16..28 字节 + 时间戳
// ---------------------------------------------------------------------------

/// 合成只带 IMU 字段的 vendor 输入帧(布局同 protocol 侧金样本):
/// accel [11:17] 三个 int16 LE;gyro pitch [26:27]、roll [29:30]、
/// yaw 低半 [18] 高半 [20]。
fn imu_vendor_frame(pitch: i16, yaw: i16, roll: i16, accel: [i16; 3]) -> [u8; 32] {
    let mut f = [0u8; 32];
    f[0] = 0x04;
    f[11..13].copy_from_slice(&accel[0].to_le_bytes());
    f[13..15].copy_from_slice(&accel[1].to_le_bytes());
    f[15..17].copy_from_slice(&accel[2].to_le_bytes());
    f[18] = yaw.to_le_bytes()[0];
    f[20] = yaw.to_le_bytes()[1];
    f[26..28].copy_from_slice(&pitch.to_le_bytes());
    f[29..31].copy_from_slice(&roll.to_le_bytes());
    f
}

/// 序列时钟(时间边界替身):按调用次序弹出给定的 monotonic µs 值。
fn step_clock(steps: Vec<u64>) -> impl FnMut() -> u64 {
    let mut steps = steps.into_iter();
    move || steps.next().unwrap_or(0)
}

#[test]
fn relays_calibrated_imu_into_ds_report_fields() {
    // 期望字节来自参考实现(legacy.py Reading → apex4-ds5 映射)独立
    // 运行的输出,整条链:pad raw → deg/s 与 g → DS raw(gyro ≈16.4
    // raw/deg/s、accel ≈8192 raw/g,从中性 0x05 blob 推导)。
    let backend = FakeUhidBackend::default();
    // 时钟:创建 t0=1s,第一帧 1.5s,第二帧 2.5s
    let mut relay = Relay::with(
        &backend,
        step_clock(vec![1_000_000, 1_500_000, 2_500_000]),
        ImuConfig::default(),
    )
    .unwrap();

    relay
        .handle_vendor(&imu_vendor_frame(1000, -500, 1000, [872, 705, -1]))
        .unwrap();

    let inputs = backend.records.lock().unwrap().inputs.clone();
    assert_eq!(inputs.len(), 1);
    let report = &inputs[0];
    // gyro = (6179, −3271, −1867) raw(roll 默认符号 −1)
    assert_eq!(&report[16..22], &[0x23, 0x18, 0x39, 0xF3, 0xB5, 0xF8]);
    // accel = (−9086, −145, 8194) raw:DS X ← −pad X、DS Y ← pad Z、DS Z ← pad Y
    assert_eq!(&report[22..28], &[0x82, 0xDC, 0x6F, 0xFF, 0x02, 0x20]);
    // 时间戳单位 ⅓ µs:(1_500_000 − 1_000_000) µs × 3 = 1_500_000
    assert_eq!(&report[28..32], &1_500_000u32.to_le_bytes());

    // 时间戳随真实流逝推进(不是常数):第二帧 elapsed 1_500_000 µs × 3
    relay
        .handle_vendor(&imu_vendor_frame(0, 0, 0, [0, -2, 805]))
        .unwrap();
    let report = &backend.records.lock().unwrap().inputs[1];
    assert_eq!(&report[28..32], &4_500_000u32.to_le_bytes());
}

#[test]
fn roll_sign_runtime_config_flips_gyro_polarity_at_the_relay() {
    // roll 符号是运行时配置项(ImuConfig 传入,工单 08 的配置档接这里):
    // 默认 −1,翻成 +1 只有第三根陀螺仪轴变号(−1867 → +1867)。
    let backend = FakeUhidBackend::default();
    let mut relay = Relay::with(
        &backend,
        step_clock(vec![0, 0]),
        ImuConfig { roll_sign: 1.0 },
    )
    .unwrap();

    relay
        .handle_vendor(&imu_vendor_frame(1000, -500, 1000, [872, 705, -1]))
        .unwrap();

    let report = backend.records.lock().unwrap().inputs[0].clone();
    assert_eq!(&report[20..22], &1867i16.to_le_bytes(), "roll raw 翻号");
    assert_eq!(
        &report[16..20],
        &[0x23, 0x18, 0x39, 0xF3],
        "pitch/yaw 两轴不受影响"
    );
}

// ---------------------------------------------------------------------------
// 背键 M1–M4 → Edge P1–P4(工单 05):byte 7 位序 ≠ 物理序的金样本对照表
// ---------------------------------------------------------------------------

/// 背键对照表:vendor byte 7 的单个位 → DS 输入报文 byte 10 的 Edge 位。
///
/// 位序 ≠ 物理序:物理左→右 M1..M4 = byte 7 的 bits **3,5,4,2**
/// (参考实现按物理序按键实测两次确认,笔记 03 §1);Edge 目标按参考
/// 实现默认序(物理左→右)paddle-left, fn1, fn2, paddle-right
/// (config.py DEFAULTS["paddles"])。期望字节独立手写,不复用实现。
const PADDLE_TABLE: [(u8, u8); 4] = [
    (0x08, 0x40), // M1(bit 3)→ Edge paddle-left(0x40)
    (0x20, 0x10), // M2(bit 5)→ Edge fn1(0x10)
    (0x10, 0x20), // M3(bit 4)→ Edge fn2(0x20)
    (0x04, 0x80), // M4(bit 2)→ Edge paddle-right(0x80)
];

#[test]
fn maps_each_back_paddle_bit_to_its_edge_button() {
    for (bit, edge) in PADDLE_TABLE {
        let backend = FakeUhidBackend::default();
        let mut relay = Relay::new(&backend).unwrap();
        let mut f = [0u8; 32];
        f[0] = 0x04;
        f[7] = bit; // 只按这一个背键
        relay.handle_vendor(&f).unwrap();
        let records = backend.records.lock().unwrap();
        assert_eq!(records.inputs.len(), 1);
        assert_eq!(
            records.inputs[0][10], edge,
            "byte 7 的 bit(值 {:#04x})应映射到 Edge 位 {:#04x}——位序≠物理序",
            bit, edge
        );
    }
}

#[test]
fn four_paddles_are_independent_and_release_clears_them() {
    let backend = FakeUhidBackend::default();
    let mut relay = Relay::new(&backend).unwrap();

    let mut f = [0u8; 32];
    f[0] = 0x04;
    f[7] = 0x3C; // bits 2–5 全按下 = M1+M2+M3+M4
    relay.handle_vendor(&f).unwrap();
    let records = backend.records.lock().unwrap();
    assert_eq!(
        records.inputs[0][10], 0xF0,
        "四键齐按 = 四个 Edge 位,互不串键"
    );
    assert_eq!(records.inputs[0][9], 0x00, "不溢出到其他按钮字节");

    // byte 7 的 bits 6/7(macOS 材料称 M5/M6;Apex 4 只有 4 个物理背键,
    // 笔记 08 #2 未验证是否恒 0)即使置位也不映射
    drop(records);
    f[7] = 0xFC;
    relay.handle_vendor(&f).unwrap();
    let records = backend.records.lock().unwrap();
    assert_eq!(records.inputs[1][10], 0xF0, "bits 6/7 不产生任何 Edge 位");

    // 松开即清(无粘键);Home 与背键共用 byte 10 互不干扰
    drop(records);
    f[7] = 0x00;
    f[8] = 0x08; // Home
    relay.handle_vendor(&f).unwrap();
    let records = backend.records.lock().unwrap();
    assert_eq!(
        records.inputs[2][10], 0x01,
        "松开全部背键后 byte 10 只剩 PS(Home)"
    );
}

#[test]
fn stick_extremes_hold_and_sequence_wraps_at_256() {
    let backend = FakeUhidBackend::default();
    let mut relay = Relay::new(&backend).unwrap();

    let mut f = [0u8; 32];
    f[0] = 0x04;
    f[21] = 0x00; // 左 X 打到底
    f[22] = 0xFF; // 左 Y 打到顶
    f[17] = 0x7E; // 右 X = 126(中心下一格)
    f[19] = 0xFE; // 右 Y = 254
    relay.handle_vendor(&f).unwrap();

    let first = backend.records.lock().unwrap().inputs[0].clone();
    assert_eq!((first[1], first[2]), (0x00, 0xFF), "端点保持 0/255");
    assert_eq!(
        (first[3], first[4]),
        (127, 254),
        "126→127(下半),254→254(上半)"
    );

    // 1000 Hz 流的常态:连续几百帧序号 u8 回绕
    for _ in 0..300 {
        relay.handle_vendor(&f).unwrap();
    }
    let inputs = &backend.records.lock().unwrap().inputs;
    assert_eq!(inputs.len(), 301);
    assert_eq!(inputs[300][7], 44, "第 301 帧序号 = 300 mod 256 = 44");
}

// ---------------------------------------------------------------------------
// 上电初期:先应答命令、数秒后才开始流式——不误报、不丢后续输入
// ---------------------------------------------------------------------------

#[test]
fn tolerates_power_on_window_of_replies_and_silence() {
    let backend = FakeUhidBackend::default();
    let mut relay = Relay::new(&backend).unwrap();

    // 窗口一:只有命令应答帧(byte 15 命令回显)
    let mut reply = vendor_frame();
    reply[15] = 0xEC; // GET_DEVICE_INFO 回显
    relay.handle_vendor(&reply).unwrap();
    let mut reply2 = vendor_frame();
    reply2[15] = 0x33; // LED 分块回显
    relay.handle_vendor(&reply2).unwrap();

    // 窗口二:其他形态的字节(hidraw 上同节点可能出现)
    relay.handle_vendor(&[0x05, 0x00, 0x00]).unwrap(); // 非 0x04
    relay.handle_vendor(&reply[..16]).unwrap(); // 短帧

    assert_eq!(
        backend.records.lock().unwrap().inputs.len(),
        0,
        "上电窗口内没有任何输入报文发出,也没有错误"
    );

    // 流式开始后输入即刻流动,且未被窗口期帧污染(seq 从 0 起)
    relay.handle_vendor(&vendor_frame()).unwrap();
    let inputs = backend.records.lock().unwrap().inputs.clone();
    assert_eq!(inputs.len(), 1, "不丢后续输入");
    assert_eq!(inputs[0][7], 0x00, "首份流式报文序号从 0 起");
    assert_eq!(
        inputs[0][10], 0xC1,
        "Home 与背键 M1/M4 正常映射(状态未被垃圾帧破坏)"
    );
}

// ---------------------------------------------------------------------------
// 会话排空:非阻塞 vendor 读 → 中继(主循环每拍调用)
// ---------------------------------------------------------------------------

use std::collections::VecDeque;
use std::io::{ErrorKind, Read};

/// 模拟非阻塞 hidraw 读:先排队帧,排空后 WouldBlock,或宣告 EOF(Ok(0))。
struct FakeVendorStream {
    chunks: VecDeque<Vec<u8>>,
    eof: bool,
}

impl Read for FakeVendorStream {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.eof {
            return Ok(0);
        }
        match self.chunks.pop_front() {
            Some(chunk) => {
                buf[..chunk.len()].copy_from_slice(&chunk);
                Ok(chunk.len())
            }
            None => Err(std::io::Error::new(ErrorKind::WouldBlock, "无数据")),
        }
    }
}

#[test]
fn drain_vendor_relays_a_batch_then_reports_backpressure_and_eof() {
    let backend = FakeUhidBackend::default();
    let mut relay = Relay::new(&backend).unwrap();

    // 一拍内的批量:命令应答帧被跳过,两帧输入各出一份 DS 报文
    let mut stream = FakeVendorStream {
        chunks: VecDeque::from(vec![
            {
                let mut reply = vendor_frame();
                reply[15] = 0xEC; // 上电窗口的命令应答
                reply.to_vec()
            },
            vendor_frame().to_vec(),
            {
                let mut f = vendor_frame();
                f[9] = 0x00; // 松开 dpad/A
                f.to_vec()
            },
        ]),
        eof: false,
    };

    relay.drain_vendor(&mut stream).unwrap();
    assert_eq!(backend.records.lock().unwrap().inputs.len(), 2);

    // 排空后 WouldBlock = 本拍结束、会话继续
    assert!(
        relay.drain_vendor(&mut stream).unwrap(),
        "WouldBlock 不结束会话"
    );
    assert_eq!(backend.records.lock().unwrap().inputs.len(), 2);

    // 内核侧关闭(EOF)= 会话结束
    stream.eof = true;
    assert!(!relay.drain_vendor(&mut stream).unwrap(), "EOF 结束会话");
}

// ---------------------------------------------------------------------------
// rumble 中继(工单 06):虚拟 DS 输出报文 → 物理手柄 05 0F,只转发一次
// ---------------------------------------------------------------------------

use common::RecordingVendor;

/// 合成一份 USB 形态 DS 输出报文(布局与 protocol 金样本测试一致)。
fn ds_output(flag0: u8, flag1: u8, motor_right: u8, motor_left: u8) -> Vec<u8> {
    let mut report = vec![0u8; 48];
    report[0] = 0x02;
    report[1] = flag0;
    report[2] = flag1;
    report[3] = motor_right;
    report[4] = motor_left;
    report
}

#[test]
fn game_rumble_output_report_is_forwarded_once_as_a_haptic_command() {
    let backend = FakeUhidBackend::default();
    let mut relay = Relay::new(&backend).unwrap();
    let mut vendor = RecordingVendor::default();

    // 游戏经 hid-playstation 写来输出报文:flag0 MOTOR,右 0xC8 / 左 0x64
    backend.push_event(UhidEvent::Output {
        rtype: 1,
        data: ds_output(0x01, 0, 0xC8, 0x64),
    });
    relay.pump_uhid(&mut vendor).unwrap();

    assert_eq!(
        vendor.frames,
        vec![vec![0x05, 0x0F, 0x64, 0xC8, 0, 0, 0, 0, 0, 0, 0, 0]],
        "一条 rumble 报文 → 恰一条 12 字节 05 0F <L> <R> 零填充帧"
    );

    // 无新事件再泵:什么都不写(每份输出报文只转发一次;无周期重发、
    // 无 watchdog——重发循环会让漏掉的停止变成活得比游戏久的震动)
    relay.pump_uhid(&mut vendor).unwrap();
    assert_eq!(vendor.frames.len(), 1, "没有新输出报文就没有新写");
}

#[test]
fn steam_stop_report_forwards_a_stop_and_unchanged_levels_are_not_rewritten() {
    let backend = FakeUhidBackend::default();
    let mut relay = Relay::new(&backend).unwrap();
    let mut vendor = RecordingVendor::default();

    let push = |backend: &FakeUhidBackend, data: Vec<u8>| {
        backend.push_event(UhidEvent::Output { rtype: 1, data });
    };

    // 游戏起震:(左 0x64, 右 0xC8)
    push(&backend, ds_output(0x01, 0, 0xC8, 0x64));
    // 同一电平再来一份:设备保持电平直到被告知,重写无意义(参考实现
    // 只在电平变化时写)
    push(&backend, ds_output(0x01, 0, 0xC8, 0x64));
    // 长震动中段的 lightbar 更新(其他有效位、电机为零):不是停止,
    // 电平保持
    push(&backend, ds_output(0x00, 0x02, 0x00, 0x00));
    // Steam 停止报文(无有效位 + 零电机)→ 转成 05 0F 00 00
    push(&backend, ds_output(0x00, 0x00, 0x00, 0x00));
    // 停止再发一遍:同样不重写
    push(&backend, ds_output(0x00, 0x00, 0x00, 0x00));

    relay.pump_uhid(&mut vendor).unwrap();

    assert_eq!(
        vendor.frames,
        vec![
            vec![0x05, 0x0F, 0x64, 0xC8, 0, 0, 0, 0, 0, 0, 0, 0],
            vec![0x05, 0x0F, 0x00, 0x00, 0, 0, 0, 0, 0, 0, 0, 0],
        ],
        "起震一次、停止一次;同电平与 lightbar-only 更新不产生写"
    );
}

// ---------------------------------------------------------------------------
// 会话收尾(工单 07):结束 = 无条件补一帧 05 0F 00 00 + 电平记忆复位
// ---------------------------------------------------------------------------

#[test]
fn stop_rumble_writes_a_zero_haptic_frame_and_resets_the_level_memory() {
    let backend = FakeUhidBackend::default();
    let mut relay = Relay::new(&backend).unwrap();
    let mut vendor = RecordingVendor::default();

    // 游戏起震:(左 0x64, 右 0xC8)
    backend.push_event(UhidEvent::Output {
        rtype: 1,
        data: ds_output(0x01, 0, 0xC8, 0x64),
    });
    relay.pump_uhid(&mut vendor).unwrap();
    assert_eq!(vendor.frames.len(), 1);

    // 会话结束(拔线/SIGTERM):必须补一帧 05 0F 00 00——手柄会保持
    // 最后收到的电平,没有这一帧震动就活得比会话久
    relay.stop_rumble(&mut vendor).unwrap();
    assert_eq!(
        vendor.frames[1],
        vec![0x05, 0x0F, 0x00, 0x00, 0, 0, 0, 0, 0, 0, 0, 0],
        "结束帧 = 12 字节零填充 05 0F 00 00"
    );

    // 电平记忆已随停震复位:游戏之后重新要求同一电平必须再写一次。
    // 若记忆没复位,去重会把这次起震吞掉,手柄保持停止
    backend.push_event(UhidEvent::Output {
        rtype: 1,
        data: ds_output(0x01, 0, 0xC8, 0x64),
    });
    relay.pump_uhid(&mut vendor).unwrap();
    assert_eq!(
        vendor.frames.len(),
        3,
        "停震复位后,同一电平的再次请求不能再被去重"
    );
}

#[test]
fn stop_rumble_writes_even_when_motors_never_ran() {
    let backend = FakeUhidBackend::default();
    let mut relay = Relay::new(&backend).unwrap();
    let mut vendor = RecordingVendor::default();

    // 无条件:从未起震也要写——电平记忆只反映"我们发过什么",不保证
    // 设备真实状态(会话中途接管、写入丢失等都可能)
    relay.stop_rumble(&mut vendor).unwrap();

    assert_eq!(
        vendor.frames,
        vec![vec![0x05, 0x0F, 0x00, 0x00, 0, 0, 0, 0, 0, 0, 0, 0]],
        "空闲会话的结束同样补一帧零电平"
    );
}

#[test]
fn rumble_forwarding_writes_nothing_to_the_virtual_device_side() {
    let backend = FakeUhidBackend::default();
    let mut relay = Relay::new(&backend).unwrap();
    let mut vendor = RecordingVendor::default();

    backend.push_event(UhidEvent::Output {
        rtype: 1,
        data: ds_output(0x01, 0, 0xFF, 0xFF),
    });
    relay.pump_uhid(&mut vendor).unwrap();

    let records = backend.records.lock().unwrap();
    assert_eq!(
        (
            records.inputs.len(),
            records.get_replies.len(),
            records.set_replies.len()
        ),
        (0, 0, 0),
        "输出报文的去向是物理手柄,不在 uhid 侧产生任何应答/输入"
    );
}
