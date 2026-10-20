//! CLI 接缝(spec Testing Decisions #3)——`apex4ctl led` 对着假传输层跑:
//! 断言分块写发出的全部命令字节(start + 50 个 data 帧的形态与顺序)、
//! ack 序列核对(1-based,头包 0xFF)与输出文案。不依赖任何硬件;
//! 应答形态照抄笔记 06 §1/§2 记录的实测 ack 语义。

use std::io;

use apex4_protocol::led::{LedEffect, LedMode, Rgb};
use apex4ctl::led::{LedRequest, run_led};
use apex4ctl::transport::FakeTransport;

/// 一条写 ack:echo 231(LED start/data 的 ack 回显),r[3] = parcel 序号。
fn write_ack(index: u8) -> Vec<u8> {
    let mut reply = [0u8; 32];
    reply[0] = 0x04;
    reply[15] = 231;
    reply[3] = index;
    reply.to_vec()
}

/// 往假传输层注入一次完整写事务的应答:头包 0xFF + 1..=50。
fn push_full_write_acks(fake: &mut FakeTransport) {
    fake.push_reply(write_ack(0xff));
    for index in 1..=50u8 {
        fake.push_reply(write_ack(index));
    }
}

fn rainbow_gradient() -> LedEffect {
    LedEffect {
        mode: LedMode::Gradient,
        colors: vec![
            Rgb::from_rgb8(0xff, 0x00, 0x00),
            Rgb::from_rgb8(0x00, 0xff, 0x00),
            Rgb::from_rgb8(0x00, 0x00, 0xff),
        ],
        speed: 30,
        brightness: 80,
    }
}

/// 完整写事务:start `05 E7 00 32`(14B 零填充)→ 50 个 data 帧
/// `05 33 <blob[i*10..i*10+10]> A0 <i>`(发送侧 0-based)。
/// blob 内容由协议接缝的金样本测试独立固定;这里核对帧形态与装载。
#[test]
fn led_write_sends_start_then_fifty_parcels_with_the_blob_bytes() {
    let mut fake = FakeTransport::new();
    push_full_write_acks(&mut fake);

    let output = run_led(
        &mut fake,
        &LedRequest {
            effect: rainbow_gradient(),
            slot: 0,
        },
    )
    .expect("完整 ack 序列必须写成功");

    let sent = fake.sent();
    assert_eq!(sent.len(), 51, "1 个 start + 50 个 data");

    // start 帧:05 E7 <slot 0> <N 50> 零填充至 14 字节
    assert_eq!(
        sent[0],
        vec![0x05, 0xe7, 0x00, 0x32, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
    );

    // 第 1 块装载 blob[0..10]:gradient 3 色的头部前 10 字节
    // 00 02(版本)|00(type)|00(loopStart)|02(loopEnd=n−1)|1e(speed 30)|
    // 50(brightness 80)|04(rgb_num)|03(mode 3)|ff(reserved 首字节)
    assert_eq!(
        sent[1],
        vec![
            0x05, 0x33, 0x00, 0x02, 0x00, 0x00, 0x02, 0x1e, 0x50, 0x04, 0x03, 0xff, 0xa0, 0x00
        ]
    );
    // 第 2 块 = reserved 的其余 10 字节(全 FF),idx 1
    assert_eq!(
        sent[2],
        vec![
            0x05, 0x33, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xa0, 0x01
        ]
    );
    // 最后一块(0-based idx 49)= blob[490..500]:未激活组全零
    assert_eq!(
        sent[50],
        vec![0x05, 0x33, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xa0, 49]
    );

    // 输出:结果、核对说明、断电语义(与工单 12 的 flash 保存衔接)
    for expected in ["槽 0", "50/50", "断电"] {
        assert!(
            output.contains(expected),
            "led 输出缺少 {expected:?}:\n{output}"
        );
    }
}

/// 槽 2:cfgId 跟着进 start 帧(LED blob 与 profile 槽一一对应)。
#[test]
fn led_write_addresses_the_requested_slot() {
    let mut fake = FakeTransport::new();
    push_full_write_acks(&mut fake);

    let output = run_led(
        &mut fake,
        &LedRequest {
            effect: LedEffect {
                mode: LedMode::On,
                colors: vec![Rgb::from_rgb8(0xff, 0xff, 0xff)],
                speed: 50,
                brightness: 50,
            },
            slot: 2,
        },
    )
    .expect("槽 2 的写事务同样成立");

    assert_eq!(fake.sent()[0][2], 2, "start 帧 byte 2 = cfgId 2");
    assert!(output.contains("槽 2"), "输出要说明写入的槽:\n{output}");
}

/// 乱序:等待第 7 块的 ack 时来了第 6 块的旧 ack(如上一轮残留的尾随
/// parcel,笔记 06 §5 陷阱 1 的写侧形态)——立即报错终止,不静默继续。
#[test]
fn out_of_order_ack_fails_the_write_with_a_clear_error() {
    let mut fake = FakeTransport::new();
    fake.push_reply(write_ack(0xff));
    for index in 1..=5u8 {
        fake.push_reply(write_ack(index));
    }
    // 第 6 块的应答错位成了 5(乱序/上一轮残留)
    fake.push_reply(write_ack(5));

    let err = run_led(
        &mut fake,
        &LedRequest {
            effect: rainbow_gradient(),
            slot: 0,
        },
    )
    .expect_err("乱序 ack 必须报错");

    assert_eq!(err.kind(), io::ErrorKind::InvalidData);
    let message = err.to_string();
    assert!(message.contains("第 6 块"), "错误要指明第几块:\n{message}");
    assert!(
        message.contains("期望 6"),
        "错误要给出期望序号(1-based):\n{message}"
    );
    assert!(message.contains("0x05"), "错误要给出实际序号 5:\n{message}");
    // 不再多发任何一帧:第 6 块之后立即终止
    assert_eq!(fake.sent().len(), 7, "1 start + 6 data 后停止");
}

/// 丢失:应答耗尽(设备静默)时,IO 超时错误原样上抛,不吞掉。
#[test]
fn missing_ack_times_out_and_propagates() {
    let mut fake = FakeTransport::new();
    fake.push_reply(write_ack(0xff));
    // 只给第 1 块的 ack,之后设备静默

    let err = run_led(
        &mut fake,
        &LedRequest {
            effect: rainbow_gradient(),
            slot: 0,
        },
    )
    .expect_err("ack 丢失必须上抛超时");

    assert_eq!(err.kind(), io::ErrorKind::TimedOut);
    assert_eq!(fake.sent().len(), 2, "1 start + 1 data 后停止");
}

/// 头包 ack 不是 0xFF(如直接回了 1-based 序号):同样立即报错。
#[test]
fn header_ack_without_ff_is_rejected() {
    let mut fake = FakeTransport::new();
    fake.push_reply(write_ack(1)); // 头包却带了序号 1

    let err = run_led(
        &mut fake,
        &LedRequest {
            effect: rainbow_gradient(),
            slot: 0,
        },
    )
    .expect_err("头包 ack 必须 0xFF");

    assert_eq!(err.kind(), io::ErrorKind::InvalidData);
    assert!(err.to_string().contains("0xFF"), "错误要点出 0xFF");
    assert_eq!(fake.sent().len(), 1, "start 后即终止,一块 data 都不发");
}

/// 不是写应答族的帧(如 E5 读 parcel 回显 229):报错而不是当 ack 用。
#[test]
fn non_write_ack_reply_is_rejected() {
    let mut fake = FakeTransport::new();
    let mut read_reply = [0u8; 32];
    read_reply[0] = 0x04;
    read_reply[15] = 229; // E5 读 parcel:echo 不在写应答族
    fake.push_reply(read_reply.to_vec());

    let err = run_led(
        &mut fake,
        &LedRequest {
            effect: rainbow_gradient(),
            slot: 0,
        },
    )
    .expect_err("非写 ack 不能当作头包应答");

    assert_eq!(err.kind(), io::ErrorKind::InvalidData);
}

/// 槽越界(4..7 是 NS 模式 profile,不归本命令):发帧之前就拒绝。
#[test]
fn slot_out_of_range_is_rejected_before_any_frame() {
    let mut fake = FakeTransport::new();
    let err = run_led(
        &mut fake,
        &LedRequest {
            effect: rainbow_gradient(),
            slot: 4,
        },
    )
    .expect_err("槽 4 不属于手柄配置槽");

    assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
    assert!(fake.sent().is_empty(), "一帧都不该发");
}

// ---------------------------------------------------------------------------
// CLI 解析:预设/颜色/选项。断电保持语义必须在帮助里说清(工单 10)。
// ---------------------------------------------------------------------------

use apex4ctl::led::{led_usage, parse_led_args};

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

#[test]
fn parses_each_preset_with_its_colour_rules() {
    // on <颜色>:常色
    let request = parse_led_args(&args(&["on", "#ff0000", "--brightness", "80"])).unwrap();
    assert_eq!(request.effect.mode, LedMode::On);
    assert_eq!(request.effect.colors, vec![Rgb::from_percent(100, 0, 0)]);
    assert_eq!(request.effect.brightness, 80);
    assert_eq!(request.effect.speed, 50, "speed 缺省 50(出厂观测值)");
    assert_eq!(request.slot, 0, "槽缺省 0");

    // breath:1–5 色,支持不带 # 的写法
    let request = parse_led_args(&args(&["breath", "7f7f7f", "--speed", "20"])).unwrap();
    assert_eq!(request.effect.mode, LedMode::Breath);
    assert_eq!(request.effect.colors, vec![Rgb::from_percent(49, 49, 49)]);
    assert_eq!(request.effect.speed, 20);

    // gradient:2–5 色
    let request = parse_led_args(&args(&[
        "gradient", "#ff0000", "#00ff00", "#0000ff", "--slot", "2",
    ]))
    .unwrap();
    assert_eq!(request.effect.mode, LedMode::Gradient);
    assert_eq!(request.effect.colors.len(), 3);
    assert_eq!(request.slot, 2);

    // off / default:不带颜色
    for preset in ["off", "default"] {
        let request = parse_led_args(&args(&[preset])).unwrap();
        assert!(request.effect.colors.is_empty(), "{preset} 不带颜色");
    }
    assert_eq!(
        parse_led_args(&args(&["off"])).unwrap().effect.mode,
        LedMode::Close
    );
    assert_eq!(
        parse_led_args(&args(&["default"])).unwrap().effect.mode,
        LedMode::Default
    );

    // rainbow:渐变 5 色的糖(红黄绿青蓝),布局规则同 gradient
    let request = parse_led_args(&args(&["rainbow", "--brightness", "100"])).unwrap();
    assert_eq!(request.effect.mode, LedMode::Gradient);
    assert_eq!(
        request.effect.colors,
        vec![
            Rgb::from_percent(100, 0, 0),
            Rgb::from_percent(100, 100, 0),
            Rgb::from_percent(0, 100, 0),
            Rgb::from_percent(0, 100, 100),
            Rgb::from_percent(0, 0, 100),
        ]
    );
    assert_eq!(request.effect.brightness, 100);
}

#[test]
fn bad_arguments_are_rejected_with_clear_messages() {
    let cases: &[(&[&str], &str)] = &[
        (&[], "预设"),
        (&["disco"], "未知预设"),
        (&["on"], "on 需要 1 个颜色"),
        (&["on", "#ff0000", "#00ff00"], "需要 1 个颜色"),
        (&["on", "zzzzzz"], "颜色"),
        (&["on", "ff00"], "颜色"),
        (&["gradient", "#ff0000"], "gradient 需要 2–5 个颜色"),
        (&["off", "#ff0000"], "off 不接受颜色"),
        (&["--speed", "101", "off"], "speed 必须在 0–100"),
        (&["off", "--speed"], "缺少参数值"),
        (&["off", "--slot", "4"], "必须在 0–3"),
        (&["off", "--disco"], "未知选项"),
    ];
    for (argv, expected_fragment) in cases {
        let err = parse_led_args(&args(argv)).expect_err(&format!("{argv:?} 必须被拒绝"));
        assert!(
            err.contains(expected_fragment),
            "{argv:?} 的报错 {err:?} 应包含 {expected_fragment:?}"
        );
    }
}

/// 帮助文案:预设清单 + 断电保持语义(立即生效但断电丢失,持久化走
/// flash 保存/工单 12 衔接)。不提供 Flow/Feedback——布局文档不足以
/// 支撑(k2 把 Flow 播成 Breath、Feedback 属 Vader 4),帮助里不出现。
#[test]
fn usage_documents_presets_and_the_persistence_semantics() {
    let usage = led_usage();
    for preset in ["on", "breath", "gradient", "rainbow", "off", "default"] {
        assert!(
            usage.contains(preset),
            "帮助必须列出预设 {preset}:\n{usage}"
        );
    }
    assert!(usage.contains("断电"), "帮助必须说清断电语义:\n{usage}");
    assert!(
        usage.contains("flash"),
        "帮助必须指出持久化路径(flash 保存):\n{usage}"
    );
    assert!(
        !usage.contains("flow"),
        "Flow 预设不存在,帮助里也不该有:\n{usage}"
    );
    assert!(!usage.contains("feedback"), "Feedback 预设不存在:\n{usage}");
}
