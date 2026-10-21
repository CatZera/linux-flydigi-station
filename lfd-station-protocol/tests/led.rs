//! 协议编解码接缝 —— LED 500B blob 布局与灯效编码的金样本测试。
//!
//! 事实来源:笔记 06 §2(LED blob 布局、per-mode loopEnd 规则)与
//! space-station-mac `docs/protocol.md` §5/§12、参考实现 `LEDConfig.swift`
//! (`ConvertLedConfigToBean` 的 k2 编码)。期望值全部为独立字面量,
//! 不用与实现相同的方式重算。

use lfd_station_protocol::led::{LED_BLOB_LEN, LedEffect, LedEncodeError, LedMode, Rgb};

/// 头部 20 字节的期望值按笔记 06 §2 的表逐字节写出(On 模式:
/// loopEnd 0,speed 50,brightness 50,rgb_num 4,mode 5,reserved 全 FF)。
#[test]
fn steady_effect_encodes_the_documented_header_and_fills_active_groups() {
    let effect = LedEffect {
        mode: LedMode::On,
        colors: vec![Rgb::from_rgb8(0xff, 0x00, 0x00)], // 红
        speed: 50,
        brightness: 50,
    };
    let blob = effect.to_blob().expect("合法灯效必须能编码");

    assert_eq!(blob.len(), LED_BLOB_LEN);
    // 版本 00 02(照抄 blob 字节序);type/ClickFeedback 仅 Feedback 模式为 1
    assert_eq!(&blob[0..2], &[0x00, 0x02]);
    assert_eq!(blob[2], 0x00, "type/ClickFeedback:非 Feedback 模式为 0");
    assert_eq!(blob[3], 0x00, "loopStart 恒 0");
    assert_eq!(
        blob[4], 0x00,
        "On 模式 loopEnd = 0(残留 gradient 的 loopEnd 会让恒亮颜色脉动)"
    );
    assert_eq!(blob[5], 50, "speed");
    assert_eq!(blob[6], 50, "brightness");
    assert_eq!(blob[7], 4, "rgb_num:Apex 4 有 4 组 LED");
    assert_eq!(blob[8], 5, "mode 5 = On(恒亮)");
    // reserved 11 字节全 FF
    assert_eq!(&blob[9..20], &[0xff; 11]);

    // 颜色通道是 0–100(%),不是 0–255:FF 00 00 → (100, 0, 0)
    // 组 0 单元 0(blob 偏移 20)与单元 9 都是该色:On 模式每个单元 = 该色
    assert_eq!(&blob[20..23], &[100, 0, 0]);
    assert_eq!(&blob[47..50], &[100, 0, 0], "组 0 的最后一个单元也是该色");
    // 组 1..3(激活组)同样填充:组 g 单元 0 的偏移 = 20 + g*30
    assert_eq!(&blob[50..53], &[100, 0, 0]);
    assert_eq!(&blob[80..83], &[100, 0, 0]);
    assert_eq!(&blob[110..113], &[100, 0, 0]);
    // 未激活组(4..16)保持全零:组 15 = 最后 30 字节
    assert_eq!(&blob[470..500], &[0; 30]);
}

/// Breath(mode 2):偶数单元放色、奇数放黑,loopEnd = 2n−1(MP §12)。
#[test]
fn breath_puts_colours_on_even_units_with_black_in_between() {
    let effect = LedEffect {
        mode: LedMode::Breath,
        colors: vec![
            Rgb::from_rgb8(0xff, 0x00, 0x00),
            Rgb::from_rgb8(0x00, 0x00, 0xff),
        ],
        speed: 50,
        brightness: 50,
    };
    let blob = effect.to_blob().unwrap();

    assert_eq!(blob[8], 2, "mode 2 = Breath");
    assert_eq!(blob[4], 3, "2 色呼吸 loopEnd = 2n−1 = 3");
    // 组 0 的 10 个单元:红、黑、蓝、黑×7(蓝 = (0,0,100))
    assert_eq!(&blob[20..23], &[100, 0, 0], "单元 0 = 红");
    assert_eq!(&blob[23..26], &[0, 0, 0], "单元 1 = 黑(呼吸的凹陷)");
    assert_eq!(&blob[26..29], &[0, 0, 100], "单元 2 = 蓝");
    assert_eq!(&blob[29..50], &[0; 21], "单元 3..10 全黑");
}

/// Gradient(mode 3):单元 0…n−1 依次放色,loopEnd = n−1(MP §12)。
/// 多色渐变即"彩虹"预设。
#[test]
fn gradient_fills_units_in_order_and_sets_loop_end_to_n_minus_1() {
    let effect = LedEffect {
        mode: LedMode::Gradient,
        colors: vec![
            Rgb::from_rgb8(0xff, 0x00, 0x00),
            Rgb::from_rgb8(0x00, 0xff, 0x00),
            Rgb::from_rgb8(0x00, 0x00, 0xff),
        ],
        speed: 30,
        brightness: 80,
    };
    let blob = effect.to_blob().unwrap();

    assert_eq!(blob[8], 3, "mode 3 = Gradient");
    assert_eq!(blob[4], 2, "3 色渐变 loopEnd = n−1 = 2");
    assert_eq!(blob[5], 30, "speed 原样进头部");
    assert_eq!(blob[6], 80, "brightness 原样进头部");
    assert_eq!(&blob[20..23], &[100, 0, 0], "单元 0 = 红");
    assert_eq!(&blob[23..26], &[0, 100, 0], "单元 1 = 绿");
    assert_eq!(&blob[26..29], &[0, 0, 100], "单元 2 = 蓝");
    assert_eq!(&blob[29..50], &[0; 21], "其余单元全黑");
}

/// Close(mode 6):不只是换 mode 字节——还要把每个单元清零(loop 0…0),
/// 否则固件会继续播上一版颜色(MP §12)。
#[test]
fn close_blanks_every_unit_of_every_group() {
    let effect = LedEffect {
        mode: LedMode::Close,
        colors: vec![],
        speed: 50,
        brightness: 50,
    };
    let blob = effect.to_blob().unwrap();

    assert_eq!(blob[8], 6, "mode 6 = Close");
    assert_eq!(blob[4], 0, "loop 0…0");
    assert_eq!(&blob[20..500], &[0; 480], "全部 16 组 × 10 单元清零");
}

/// Default(mode 7):固件不会自己填颜色——mode 7 + 全黑单元 = 一片黑。
/// 必须复制出厂 profile 的 loop 与颜色:loop 0…2、单元蓝/红/绿、4 组
/// (k2 default_mapping_*.dat,MP §12)。
#[test]
fn default_copies_the_factory_profile_loop_and_colours() {
    let effect = LedEffect {
        mode: LedMode::Default,
        colors: vec![],
        speed: 50,
        brightness: 50,
    };
    let blob = effect.to_blob().unwrap();

    assert_eq!(blob[8], 7, "mode 7 = Default");
    assert_eq!(blob[4], 2, "出厂 profile 的 loop 是 0…2");
    // 组 0:蓝(0,0,100)、红(100,0,0)、绿(0,100,0)、黑×7
    assert_eq!(&blob[20..23], &[0, 0, 100]);
    assert_eq!(&blob[23..26], &[100, 0, 0]);
    assert_eq!(&blob[26..29], &[0, 100, 0]);
    assert_eq!(&blob[29..50], &[0; 21]);
    // 组 3(最后一个激活组)同样填充;组 4 起全黑
    assert_eq!(&blob[110..113], &[0, 0, 100], "组 3 单元 0 = 蓝");
    assert_eq!(&blob[440..470], &[0; 30], "组 14 全黑");
}

/// 颜色数约束(Space Station UI,MP §12):Gradient 2–5、Breath 1–5、
/// On 1、Default/Close 0。构造不出的组合宁可报错,不猜布局。
#[test]
fn colour_counts_outside_the_mode_rules_are_errors_not_guesses() {
    let base = |mode, colors| LedEffect {
        mode,
        colors,
        speed: 50,
        brightness: 50,
    };
    let red = || Rgb::from_rgb8(0xff, 0x00, 0x00);

    // Gradient 1 色 / 6 色:越界
    assert_eq!(
        base(LedMode::Gradient, vec![red()]).to_blob(),
        Err(LedEncodeError::ColorCount {
            mode: LedMode::Gradient,
            got: 1
        })
    );
    assert_eq!(
        base(LedMode::Gradient, vec![red(); 6]).to_blob(),
        Err(LedEncodeError::ColorCount {
            mode: LedMode::Gradient,
            got: 6
        })
    );
    // Breath 6 色:越界
    assert_eq!(
        base(LedMode::Breath, vec![red(); 6]).to_blob(),
        Err(LedEncodeError::ColorCount {
            mode: LedMode::Breath,
            got: 6
        })
    );
    // On 0 色 / 2 色
    assert_eq!(
        base(LedMode::On, vec![]).to_blob(),
        Err(LedEncodeError::ColorCount {
            mode: LedMode::On,
            got: 0
        })
    );
    assert_eq!(
        base(LedMode::On, vec![red(), red()]).to_blob(),
        Err(LedEncodeError::ColorCount {
            mode: LedMode::On,
            got: 2
        })
    );
    // Close/Default 不接受颜色
    assert_eq!(
        base(LedMode::Close, vec![red()]).to_blob(),
        Err(LedEncodeError::ColorCount {
            mode: LedMode::Close,
            got: 1
        })
    );
    assert_eq!(
        base(LedMode::Default, vec![red()]).to_blob(),
        Err(LedEncodeError::ColorCount {
            mode: LedMode::Default,
            got: 1
        })
    );
}

/// speed/brightness 是 0–100 的单字节百分比字段,越界报错。
#[test]
fn speed_and_brightness_out_of_range_are_errors() {
    let mut effect = LedEffect {
        mode: LedMode::On,
        colors: vec![Rgb::from_rgb8(0xff, 0x00, 0x00)],
        speed: 101,
        brightness: 50,
    };
    assert_eq!(
        effect.to_blob(),
        Err(LedEncodeError::ValueOutOfRange {
            field: "speed",
            got: 101
        })
    );
    effect.speed = 50;
    effect.brightness = 200;
    assert_eq!(
        effect.to_blob(),
        Err(LedEncodeError::ValueOutOfRange {
            field: "brightness",
            got: 200
        })
    );
    // 0 与 100 都是合法端点
    effect.brightness = 0;
    assert!(effect.to_blob().is_ok());
    effect.speed = 100;
    effect.brightness = 100;
    assert!(effect.to_blob().is_ok());
}

/// 8 位 sRGB → 百分比换算照抄参考实现 `Unit(rgb8:)` 的截断除法
/// `Int(c) * 100 / 255`;直接百分比构造超 100 截到 100。
#[test]
fn rgb8_scaling_and_percent_clamp_match_the_reference() {
    assert_eq!(
        Rgb::from_rgb8(0xff, 0x00, 0x00),
        Rgb::from_percent(100, 0, 0)
    );
    // 0x7F = 127 → 12700/255 = 49(截断)
    assert_eq!(Rgb::from_rgb8(0x7f, 0, 0), Rgb::from_percent(49, 0, 0));
    // 0x80 = 128 → 12800/255 = 50(截断)
    assert_eq!(Rgb::from_rgb8(0x80, 0, 0), Rgb::from_percent(50, 0, 0));
    assert_eq!(Rgb::from_percent(150, 0, 0), Rgb::from_percent(100, 0, 0));
}

// ---------------------------------------------------------------------------
// 分块写传输:05 E7 start + 05 33 data,ack 索引 1-based、头包 0xFF。
// 帧形态照抄参考实现 Framing.swift `DInput.writeParcels`:start 与 data
// 都是 14 字节零填充(短写在部分方言下被固件忽略)。
// ---------------------------------------------------------------------------

use lfd_station_protocol::command::{
    CMD_READ_LED_BLOB, CMD_WRITE_LED_DATA, CMD_WRITE_LED_START, PARCEL_FRAME_LEN,
    SPECIFY_CONFIG_ID, is_write_ack_echo, parse_led_write_ack,
};
use lfd_station_protocol::led::{encode_led_parcel, encode_led_write_start};

/// start 帧:`05 E7 <cfgId> <N>` 零填充至 14 字节(参考实现的 header 同长)。
#[test]
fn write_start_frame_is_05_e7_cfgid_n_padded_to_14_bytes() {
    let frame = encode_led_write_start(0, 50);
    assert_eq!(frame.len(), PARCEL_FRAME_LEN);
    assert_eq!(
        frame,
        [0x05, 0xe7, 0x00, 0x32, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
    );
    // 槽 2、50 parcel:cfgId 跟在 E7 后、N 跟在 cfgId 后(LED 与 config 的
    // 参数序不同:config 是 `05 EA <N> A0 <cfgId>`,照抄不混用)
    assert_eq!(
        encode_led_write_start(2, 50),
        [0x05, 0xe7, 0x02, 0x32, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
    );
}

/// data 帧:`05 33 <10 B> A0 <idx>`,idx 是 0-based 发送序号
/// (ack 里的 1-based 是固件应答侧的约定,两者差 1)。
#[test]
fn write_parcel_frame_carries_10_bytes_then_a0_then_zero_based_index() {
    let data = [0x00, 0x02, 0x00, 0x00, 0x00, 0x32, 0x32, 0x04, 0x05, 0xff];
    let frame = encode_led_parcel(0, &data);
    assert_eq!(frame.len(), PARCEL_FRAME_LEN);
    assert_eq!(frame[0], 0x05);
    assert_eq!(frame[1], CMD_WRITE_LED_DATA);
    assert_eq!(&frame[2..12], &data);
    assert_eq!(frame[12], SPECIFY_CONFIG_ID);
    assert_eq!(frame[13], 0, "发送侧 idx 0-based");

    let next = encode_led_parcel(1, &[0xff; 10]);
    assert_eq!(next[13], 1, "第二块 idx = 1");
}

/// 写应答判别:echo 属于写应答族 {234, 231, 51}(笔记 06 §4,DInput 实测),
/// r[3] 是 1-based parcel 序号,头包 ack 为 0xFF。
#[test]
fn write_ack_yields_the_one_based_parcel_index_or_ff_header() {
    let mut header_ack = [0u8; 32];
    header_ack[0] = 0x04;
    header_ack[15] = 0xe7; // echo 231
    header_ack[3] = 0xff; // 头包 ack
    assert_eq!(parse_led_write_ack(&header_ack), Some(0xff));

    let mut parcel5 = header_ack;
    parcel5[3] = 5;
    assert_eq!(
        parse_led_write_ack(&parcel5),
        Some(5),
        "1-based 序号原样给出"
    );

    // echo 51(0x33)/234(0xEA)同属写应答族(config 分块共用同一族)
    let mut echo51 = header_ack;
    echo51[15] = 51;
    assert_eq!(parse_led_write_ack(&echo51), Some(0xff));
    let mut echo234 = header_ack;
    echo234[15] = 234;
    assert_eq!(parse_led_write_ack(&echo234), Some(0xff));

    // 普通输入帧(byte 15 不在回显集合)与读应答(229)都不是写应答
    let mut plain = [0u8; 32];
    plain[0] = 0x04;
    plain[15] = 0x1a;
    assert_eq!(parse_led_write_ack(&plain), None);
    let mut read_reply = [0u8; 32];
    read_reply[0] = 0x04;
    read_reply[15] = 229;
    assert_eq!(
        parse_led_write_ack(&read_reply),
        None,
        "E5 读 parcel 不是写 ack"
    );
    // 短帧一概拒绝
    assert_eq!(parse_led_write_ack(&header_ack[..31]), None);
}

/// 照抄守卫:写应答族与读/写命令 id 与参考实现 DInput.Cmd 逐字一致。
#[test]
fn led_wire_constants_match_reference_verbatim() {
    assert_eq!(CMD_READ_LED_BLOB, 229, "0xE5");
    assert_eq!(CMD_WRITE_LED_START, 231, "0xE7");
    assert_eq!(CMD_WRITE_LED_DATA, 51, "0x33");
    assert_eq!(PARCEL_FRAME_LEN, 14);
    assert_eq!(SPECIFY_CONFIG_ID, 0xa0);
    for echo in [234u8, 231, 51] {
        assert!(is_write_ack_echo(echo), "{echo} 必须在写应答族里");
    }
    assert!(!is_write_ack_echo(229), "E5 读应答不在写应答族");
    assert!(!is_write_ack_echo(236), "236 设备信息不在写应答族");
}
