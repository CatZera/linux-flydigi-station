//! 图像转换接缝测试(工单 M4-4/01):任意图片 → 160×80 LVGL bin 帧。
//!
//! 期望值全部独立取自协议原文(materials/github/flydigi-space-station-mac/docs/protocol.md §6):
//! 头 4B Little-Endian `04 80 02 0A`、像素 160×80 RGB565 **大端** row-major、
//! 帧总长 25 604 B、量化 `min(31|63, floor(c/8|4 + 0.5))`、GIF ≤35 帧、延时取 GIF centisecond。

use image::{DynamicImage, ImageBuffer, Rgb};

/// 合成纯色 PNG(指定尺寸)。
fn solid_png(w: u32, h: u32, rgb: [u8; 3]) -> Vec<u8> {
    let img = DynamicImage::ImageRgb8(ImageBuffer::from_pixel(w, h, Rgb(rgb)));
    let mut v = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut v), image::ImageFormat::Png)
        .unwrap();
    v
}

#[test]
fn static_png_converts_to_a_single_frame_with_zero_delay() {
    let png = solid_png(8, 8, [0, 0, 0]);

    let anim = lfd_station_screen::convert(&png).expect("静态 PNG 必须能转换");

    assert_eq!(anim.frames.len(), 1, "静态图必须恰好一帧");
    // 协议原文:Frame size = 4 + 25600 = 25 604 B(字面量,独立于实现的常量推导)
    assert_eq!(anim.frames[0].len(), 25_604);
    assert_eq!(anim.delays_ms, vec![0], "静态图无动画语义,延时为 0");
}

#[test]
fn frame_header_is_the_gold_bytes_04_80_02_0a() {
    // 协议原文逐字:cf=4 | w=160<<10 | h=80<<21,Little-Endian → 04 80 02 0A
    let png = solid_png(8, 8, [255, 255, 255]);

    let anim = lfd_station_screen::convert(&png).expect("任意静态图必须能转换");

    assert_eq!(&anim.frames[0][..4], &[0x04, 0x80, 0x02, 0x0A]);
}

/// 断言整帧像素区(跳过 4B 头)每个 RGB565 大端字节对都等于期望值。
fn assert_all_pixels(frame: &[u8; 25_604], expect_hi: u8, expect_lo: u8) {
    let bad = frame[4..]
        .chunks_exact(2)
        .enumerate()
        .find(|(_i, px)| px != &[expect_hi, expect_lo]);
    assert!(
        bad.is_none(),
        "存在不符像素:第 {:?} 个应为 {:02X} {:02X}",
        bad.map(|(i, _)| i),
        expect_hi,
        expect_lo
    );
}

#[test]
fn quantisation_boundaries_round_half_up_and_clamp() {
    // 手算期望(协议公式 floor(c/8+0.5) / floor(c/4+0.5),再 min 钳位):
    //   (0,0,0)    → R5=0  G6=0  B5=0  → 0x0000 → 00 00
    //   (127,127,127) → R5=floor(16.375)=16 G6=floor(32.25)=32 B5=16 → 0x8410 → 84 10
    //   (128,128,128) → R5=floor(16.5)=16  G6=floor(32.5)=32  B5=16 → 0x8410 → 84 10(与 127 同值:半舍入边界)
    //   (255,255,255) → R5=min(31,32)=31 G6=min(63,64)=63 B5=31 → 0xFFFF → FF FF(钳位)
    let cases: [(u8, u8, u8, u8, u8); 4] = [
        (0, 0, 0, 0x00, 0x00),
        (127, 127, 127, 0x84, 0x10),
        (128, 128, 128, 0x84, 0x10),
        (255, 255, 255, 0xFF, 0xFF),
    ];
    for (r, g, b, hi, lo) in cases {
        let png = solid_png(8, 8, [r, g, b]);
        let anim = lfd_station_screen::convert(&png).expect("纯色图必须能转换");
        // 纯色图在任何重采样下仍是纯色:全部 12800 像素必须等于期望字节对
        assert_all_pixels(&anim.frames[0], hi, lo);
    }
}

#[test]
fn quantisation_is_per_channel_independent() {
    // 混合通道边界手算:(255,127,0) → R5=31 G6=32 B5=0 → (31<<11)|(32<<5) = 0xFC00 → FC 00
    let png = solid_png(8, 8, [255, 127, 0]);
    let anim = lfd_station_screen::convert(&png).expect("纯色图必须能转换");
    assert_all_pixels(&anim.frames[0], 0xFC, 0x00);
}
