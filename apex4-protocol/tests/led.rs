//! 协议编解码接缝 —— LED 500B blob 布局与灯效编码的金样本测试。
//!
//! 事实来源:笔记 06 §2(LED blob 布局、per-mode loopEnd 规则)与
//! space-station-mac `docs/protocol.md` §5/§12、参考实现 `LEDConfig.swift`
//! (`ConvertLedConfigToBean` 的 k2 编码)。期望值全部为独立字面量,
//! 不用与实现相同的方式重算。

use apex4_protocol::led::{LED_BLOB_LEN, LedEffect, LedMode, Rgb};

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
