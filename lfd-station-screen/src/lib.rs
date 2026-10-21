//! LCD 小面板图像转换(工单 M4-4/01):任意图片 → 160×80 LVGL bin 帧。
//!
//! # 格式(协议原文 protocol.md §6,逐字)
//!
//! 帧二进制 = 4B 头(Little-Endian u32:`cf | w<<10 | h<<21`;cf=4、w=160、h=80
//! → 字节 `04 80 02 0A`)+ 160×80 RGB565 **大端**(逐像素字节交换)row-major,
//! 帧总长 25 604 B。量化:`R5 = min(31, floor(R/8 + 0.5))`、`G6 = min(63, floor(G/4 + 0.5))`、
//! `B5 = min(31, floor(B/8 + 0.5))`(整数等价:`(c+4)>>3` / `(c+2)>>2` 再钳位)。
//!
//! GIF:≤35 帧(k2 上限,超限前置拒绝),帧缩放到 160×80,帧延时取 GIF
//! duration(centisecond)→ 毫秒。静态图延时记 0。
//!
//! # 缩放策略
//!
//! 任意输入尺寸一律**拉伸(fill/stretch)**到 160×80——不保持宽高比、无留边,
//! 与 Space Station 面板预览的行为一致;letterbox(等比留黑边)留作后续选项。
//! 重采样用最近邻(`FilterType::Nearest`):确定性、可逐字节金样本测试;
//! 更高质量的滤波器不影响本 crate 的格式契约。
//!
//! Alpha 通道舍弃:RGB565 TRUE_COLOR 无透明,透明像素按其解码出的 RGB(通常为黑)处理。

use image::codecs::gif::GifDecoder;
use image::imageops::FilterType;
use image::{AnimationDecoder, DynamicImage, GenericImageView};

/// 面板物理宽度(像素)。
pub const FRAME_WIDTH: u32 = 160;
/// 面板物理高度(像素)。
pub const FRAME_HEIGHT: u32 = 80;
/// 单帧总长:4B 头 + 160×80×2B 像素 = 25 604。
pub const FRAME_LEN: usize = 4 + FRAME_WIDTH as usize * FRAME_HEIGHT as usize * 2;
/// GIF 帧数上限(k2,超限前置拒绝)。
pub const MAX_FRAMES: usize = 35;

/// 一段可上传的面板内容:逐帧 LVGL bin 与逐帧延时(毫秒)。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Animation {
    /// 每帧 25 604 B,顺序即播放顺序。
    pub frames: Vec<[u8; FRAME_LEN]>,
    /// 与 `frames` 等长;静态图为 `[0]`。
    pub delays_ms: Vec<u32>,
}

/// 转换失败形态。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConvertError {
    /// 输入字节不是可解码的图像。
    Undecodable,
    /// GIF 帧数超过上限(解码后、逐帧转换前拒绝)。
    TooManyFrames { frames: usize, max: usize },
}

impl std::fmt::Display for ConvertError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ConvertError::Undecodable => write!(f, "输入不是可解码的图像"),
            ConvertError::TooManyFrames { frames, max } => {
                write!(f, "GIF 帧数 {frames} 超过上限 {max}")
            }
        }
    }
}

impl std::error::Error for ConvertError {}

/// 把任意图像字节(PNG/静态图或 GIF)转换成面板动画帧序列。
///
/// GIF 逐帧输出,延时取自 GIF 的 centisecond(→毫秒);静态图输出单帧、延时 0。
/// GIF 超过 [`MAX_FRAMES`] 帧在逐帧转换前即拒绝。
pub fn convert(data: &[u8]) -> Result<Animation, ConvertError> {
    let format = image::guess_format(data).map_err(|_| ConvertError::Undecodable)?;
    if format == image::ImageFormat::Gif {
        return convert_gif(data);
    }
    let img = image::load_from_memory(data).map_err(|_| ConvertError::Undecodable)?;
    Ok(Animation {
        frames: vec![encode_frame(&img)],
        delays_ms: vec![0],
    })
}

/// GIF → 帧序列:先整段解码、核对帧数(前置拒绝),再逐帧编码。
fn convert_gif(data: &[u8]) -> Result<Animation, ConvertError> {
    let decoder =
        GifDecoder::new(std::io::Cursor::new(data)).map_err(|_| ConvertError::Undecodable)?;
    let frames = decoder
        .into_frames()
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| ConvertError::Undecodable)?;
    if frames.len() > MAX_FRAMES {
        return Err(ConvertError::TooManyFrames {
            frames: frames.len(),
            max: MAX_FRAMES,
        });
    }
    let mut out = Vec::with_capacity(frames.len());
    let mut delays = Vec::with_capacity(frames.len());
    for frame in frames {
        // GIF 解码器给出的延时已是毫秒比值(centisecond×10,分母 1)
        let (numer, denom) = frame.delay().numer_denom_ms();
        delays.push(numer / denom);
        out.push(encode_frame(&DynamicImage::ImageRgba8(frame.into_buffer())));
    }
    Ok(Animation {
        frames: out,
        delays_ms: delays,
    })
}

/// 单帧编码:拉伸到 160×80,写头 + RGB565 大端像素。
fn encode_frame(img: &DynamicImage) -> [u8; FRAME_LEN] {
    let scaled = if img.dimensions() == (FRAME_WIDTH, FRAME_HEIGHT) {
        img.clone()
    } else {
        img.resize_exact(FRAME_WIDTH, FRAME_HEIGHT, FilterType::Nearest)
    };
    let rgba = scaled.to_rgba8();

    // cf=4 | w<<10 | h<<21,Little-Endian → 04 80 02 0A
    let header: u32 = 4 | (FRAME_WIDTH << 10) | (FRAME_HEIGHT << 21);
    let mut out = [0u8; FRAME_LEN];
    out[..4].copy_from_slice(&header.to_le_bytes());

    for (i, px) in rgba.pixels().enumerate() {
        let [r, g, b, _a] = px.0;
        // floor(c/8 + 0.5) == (c+4)>>3、floor(c/4 + 0.5) == (c+2)>>2,再按通道位宽钳位
        let r5 = ((r as u16 + 4) >> 3).min(31);
        let g6 = ((g as u16 + 2) >> 2).min(63);
        let b5 = ((b as u16 + 4) >> 3).min(31);
        let rgb565: u16 = (r5 << 11) | (g6 << 5) | b5;
        out[4 + i * 2..4 + i * 2 + 2].copy_from_slice(&rgb565.to_be_bytes());
    }
    out
}
