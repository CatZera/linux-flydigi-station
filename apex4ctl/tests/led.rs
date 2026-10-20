//! CLI 接缝(spec Testing Decisions #3)——`apex4ctl led` 对着假传输层跑:
//! 断言分块写发出的全部命令字节(start + 50 个 data 帧的形态与顺序)、
//! ack 序列核对(1-based,头包 0xFF)与输出文案。不依赖任何硬件;
//! 应答形态照抄笔记 06 §1/§2 记录的实测 ack 语义。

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
