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
