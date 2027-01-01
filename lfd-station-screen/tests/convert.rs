//! 图像转换接缝测试(工单 M4-4/01):任意图片 → 160×80 LVGL bin 帧。
//!
//! 期望值全部独立取自协议原文(materials/github/flydigi-space-station-mac/docs/protocol.md §6):
//! 头 4B Little-Endian `04 80 02 0A`、像素 160×80 RGB565 **大端** row-major、
//! 帧总长 25 604 B、量化 `min(31|63, floor(c/8|4 + 0.5))`、GIF ≤35 帧、延时取 GIF centisecond。

use image::codecs::gif::GifEncoder;
use image::{Delay, DynamicImage, Frame, ImageBuffer, Rgb};

/// 合成纯色 PNG(指定尺寸)。
fn solid_png(w: u32, h: u32, rgb: [u8; 3]) -> Vec<u8> {
    let img = DynamicImage::ImageRgb8(ImageBuffer::from_pixel(w, h, Rgb(rgb)));
    img_to_png(&img)
}

/// 合成 GIF:逐帧纯色,延时为毫秒(10 的倍数,GIF centisecond 精确往返,探测已证)。
fn solid_gif(w: u32, h: u32, frames: &[[u8; 3]], delays_ms: &[u32]) -> Vec<u8> {
    assert_eq!(frames.len(), delays_ms.len());
    let mut v = Vec::new();
    let mut enc = GifEncoder::new(&mut v);
    for (rgb, ms) in frames.iter().zip(delays_ms) {
        let img = DynamicImage::ImageRgb8(ImageBuffer::from_pixel(w, h, Rgb(*rgb)));
        enc.encode_frame(Frame::from_parts(
            img.to_rgba8(),
            0,
            0,
            Delay::from_numer_denom_ms(*ms, 1),
        ))
        .unwrap();
    }
    drop(enc);
    v
}

/// 合成左红右蓝的双色 PNG(左半 `w/2` 列红、其余列蓝)。
fn half_red_half_blue_png(w: u32, h: u32) -> Vec<u8> {
    let mut buf = ImageBuffer::new(w, h);
    for y in 0..h {
        for x in 0..w {
            let color = if x < w / 2 { [255, 0, 0] } else { [0, 0, 255] };
            buf.put_pixel(x, y, Rgb(color));
        }
    }
    img_to_png(&DynamicImage::ImageRgb8(buf))
}

fn img_to_png(img: &DynamicImage) -> Vec<u8> {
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
        .as_chunks::<2>()
        .0
        .iter()
        .enumerate()
        .find(|(_i, px)| **px != [expect_hi, expect_lo]);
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

/// 取帧内 (x, y) 像素的 RGB565 大端字节对。row-major:偏移 4 + (y*160 + x)*2。
fn pixel(frame: &[u8; 25_604], x: usize, y: usize) -> [u8; 2] {
    let off = 4 + (y * 160 + x) * 2;
    [frame[off], frame[off + 1]]
}

#[test]
fn pixels_are_rgb565_big_endian_row_major() {
    // 160×80 原生尺寸(无重采样):左半红、右半蓝。
    // 手算:红 (255,0,0) → 0xF800 → 大端字节 F8 00;蓝 (0,0,255) → 0x001F → 00 1F。
    // 大端 = 高字节在前;若实现误写小端,红将变成 00 F8,此测试即红。
    let png = half_red_half_blue_png(160, 80);

    let anim = lfd_station_screen::convert(&png).expect("原生尺寸图必须能转换");
    let frame = &anim.frames[0];

    // row-major 抽查:四角与中线两侧
    assert_eq!(pixel(frame, 0, 0), [0xF8, 0x00], "左上角必须是红");
    assert_eq!(pixel(frame, 79, 0), [0xF8, 0x00], "首行最后一列红");
    assert_eq!(pixel(frame, 80, 0), [0x00, 0x1F], "首行第 81 列起必须是蓝");
    assert_eq!(pixel(frame, 159, 0), [0x00, 0x1F]);
    assert_eq!(
        pixel(frame, 0, 79),
        [0xF8, 0x00],
        "末行首列仍是红(row-major 纵向连续)"
    );
    assert_eq!(pixel(frame, 159, 79), [0x00, 0x1F]);

    // 全帧核对:每行前 80 像素红、后 80 像素蓝
    for y in 0..80 {
        for x in 0..160 {
            let expect = if x < 80 { [0xF8, 0x00] } else { [0x00, 0x1F] };
            assert_eq!(pixel(frame, x, y), expect, "像素 ({x},{y})");
        }
    }
}

#[test]
fn arbitrary_input_size_stretches_to_160x80_and_header_stays_panel_size() {
    // 2×1 输入(image crate 可靠编解码,探测已证):头仍按面板 160×80 输出,与输入尺寸无关。
    let png = half_red_half_blue_png(2, 1);

    let anim = lfd_station_screen::convert(&png).expect("任意尺寸图必须能转换");
    let frame = &anim.frames[0];

    assert_eq!(
        &frame[..4],
        &[0x04, 0x80, 0x02, 0x0A],
        "头恒为 160×80,不随输入变"
    );
    // 拉伸策略:单列红像素放大为左 80 列,蓝为右 80 列(最近邻,确定性)
    for y in 0..80 {
        for x in 0..160 {
            let expect = if x < 80 { [0xF8, 0x00] } else { [0x00, 0x1F] };
            assert_eq!(pixel(frame, x, y), expect, "2×1 拉伸后像素 ({x},{y})");
        }
    }
}

#[test]
fn gif_converts_every_frame_with_centisecond_delays() {
    // 3 帧 2×1 GIF,延时 100/250/50 ms(GIF 内部即 10/25/5 centisecond)。
    let gif = solid_gif(
        2,
        1,
        &[[255, 0, 0], [0, 255, 0], [0, 0, 255]],
        &[100, 250, 50],
    );

    let anim = lfd_station_screen::convert(&gif).expect("GIF 必须能转换");

    assert_eq!(anim.frames.len(), 3, "GIF 每一帧都要输出");
    assert_eq!(
        anim.delays_ms,
        vec![100, 250, 50],
        "延时取 GIF centisecond×10"
    );
    for (i, frame) in anim.frames.iter().enumerate() {
        assert_eq!(frame.len(), 25_604, "第 {i} 帧缩放到 160×80 后仍为完整帧");
    }
    // 帧内容按序:红 → 全像素 F8 00;绿 → 07 E0;蓝 → 00 1F(手算)
    assert_all_pixels(&anim.frames[0], 0xF8, 0x00);
    assert_all_pixels(&anim.frames[1], 0x07, 0xE0);
    assert_all_pixels(&anim.frames[2], 0x00, 0x1F);
}

#[test]
fn gif_at_35_frame_limit_is_accepted_but_36_is_rejected_upfront() {
    // 协议原文:max 35 frames for k2。35 帧恰好放行。
    let (colors, delays): (Vec<[u8; 3]>, Vec<u32>) = (0..35).map(|i| ([i as u8, 0, 0], 20)).unzip();
    let gif = solid_gif(2, 1, &colors, &delays);
    let anim = lfd_station_screen::convert(&gif).expect("35 帧在上限内必须放行");
    assert_eq!(anim.frames.len(), 35);
    assert_eq!(anim.delays_ms.len(), 35);

    // 36 帧:解码后、逐帧转换前拒绝(前置),携带帧数与上限。
    let (colors, delays): (Vec<[u8; 3]>, Vec<u32>) = (0..36).map(|i| ([i as u8, 0, 0], 20)).unzip();
    let gif = solid_gif(2, 1, &colors, &delays);
    let err = lfd_station_screen::convert(&gif).expect_err("36 帧必须被拒绝");
    assert_eq!(
        err,
        lfd_station_screen::ConvertError::TooManyFrames {
            frames: 36,
            max: 35
        }
    );
}

#[test]
fn garbage_bytes_are_rejected_as_undecodable() {
    let cases: [&[u8]; 3] = [
        b"",
        "这不是图像,只是普通文本字节".as_bytes(),
        b"GIF89a\x01\x00\x01\x00\x00\x00\x00", // 有 GIF 魔数但流残缺
    ];
    for data in cases {
        let err = lfd_station_screen::convert(data).expect_err("非图像字节必须被拒绝");
        assert_eq!(err, lfd_station_screen::ConvertError::Undecodable);
    }
}
