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
