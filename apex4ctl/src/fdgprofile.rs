//! `.fdgprofile` 格式兼容(工单 13):与 mac 项目(飞智空间站 macOS
//! 移植)的配置档格式互导。
//!
//! 事实(笔记 06 §3.2、笔记 08 #12):`.fdgprofile` 文件就是**原始
//! config blob 本身**(无包装)——v3.0 布局 790 字节;v3.1 固件为
//! 840 字节(本固件未见,按 blob 头 protoVersion 识别)。互导即取出
//! `.ap4dump`(docs/dump-format.md)offset 30 起的 config 段或反向
//! 包回,不需要二次解析 blob 内部字段。
//!
//! 导入方向的已知限制(`.fdgprofile` 不携带、按文档补齐并在帮助与
//! README 说明):LED 段为按笔记 06 §2 重构的出厂默认渐变;mac/固件
//! 元数据为 0;DeviceType 记 84(本套件仅支持 Apex 4)。

use std::io;

use apex4_protocol::led::{
    DEFAULT_BRIGHTNESS, DEFAULT_SPEED, LED_BLOB_LEN, LedEffect, LedMode, Rgb,
};

use crate::config::{DUMP_FORMAT_VERSION, DUMP_HEADER_LEN, DUMP_MAGIC};

/// v3.0 布局的 config blob 长度(字节)。
pub const FDG_LEN_V30: usize = 790;

/// v3.1 布局的 config blob 长度(字节)。本固件未见,但 SS4 SDK 存在
/// 该布局(笔记 08 #12),导入按头识别。
pub const FDG_LEN_V31: usize = 840;

/// `.fdgprofile` 的布局版本:由 blob 头 protoVersion(blob[0..2],LE)
/// 识别,与文件长度互相印证(笔记 06 §3、笔记 08 #12)。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileLayout {
    /// v3.0(protoVersion `00 03`),790 字节。
    V30,
    /// v3.1(protoVersion `01 03`),840 字节;本固件未见该布局。
    V31,
}

/// 一次成功导入的结果。
#[derive(Debug)]
pub struct FdgImport {
    /// 完整的 v1 `.ap4dump` 文件字节,可直接写盘、供 restore 使用。
    pub file_bytes: Vec<u8>,
    /// config blob 字节数(790 = v3.0、840 = v3.1)。
    pub config_len: usize,
    /// 识别出的布局版本(v3.1 时 CLI 应提示该布局未在本固件验证)。
    pub layout: ProfileLayout,
}

/// 把一份 `.fdgprofile`(原始 config blob)包成可 restore 的 v1
/// `.ap4dump`。
///
/// `dumped_at_unix` 由调用方注入(SystemTime),同 [`crate::config`]
/// 的口径。长度与 blob 头互相印证:不符按损坏文件拒绝,不猜
/// (docs/dump-format.md 读取端校验第 3 条)。
pub fn import_fdg_profile(fdg: &[u8], slot: u8, dumped_at_unix: u64) -> io::Result<FdgImport> {
    let layout = identify_layout(fdg)?;
    let led = factory_led_blob();
    let mut out = Vec::with_capacity(DUMP_HEADER_LEN + fdg.len() + led.len());
    out.extend_from_slice(&DUMP_MAGIC);
    out.extend_from_slice(&DUMP_FORMAT_VERSION.to_le_bytes());
    out.push(slot);
    out.push(84); // DeviceType 84 = Apex 4
    out.extend_from_slice(&[0; 4]); // mac 未知
    out.extend_from_slice(&[0; 2]); // 固件未知
    out.extend_from_slice(&dumped_at_unix.to_le_bytes());
    out.extend_from_slice(&(fdg.len() as u16).to_le_bytes());
    out.extend_from_slice(&(led.len() as u16).to_le_bytes());
    out.extend_from_slice(fdg);
    out.extend_from_slice(&led);

    Ok(FdgImport {
        config_len: fdg.len(),
        layout,
        file_bytes: out,
    })
}

/// 识别 `.fdgprofile` 布局:blob 头 protoVersion 与文件长度必须互相
/// 印证——长度不在已知集合、或版本与长度矛盾(如 790B 配 v3.1 头),
/// 都是损坏/不可识别文件,报错并说明观察到的两个事实。
fn identify_layout(fdg: &[u8]) -> io::Result<ProfileLayout> {
    let observed_len = fdg.len();
    let observed_ver = if fdg.len() >= 2 {
        format!("{:02x?}", &fdg[0..2])
    } else {
        format!("{:02x?}", fdg) // 连 2 字节头都不够,原样展示
    };
    match (fdg.len(), fdg.first().copied(), fdg.get(1).copied()) {
        (FDG_LEN_V30, Some(0x00), Some(0x03)) => Ok(ProfileLayout::V30),
        (FDG_LEN_V31, Some(0x01), Some(0x03)) => Ok(ProfileLayout::V31),
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "不是可识别的 .fdgprofile:文件 {observed_len} 字节、头部版本 {observed_ver};\
                 期望 00 03(v3.0)配 {FDG_LEN_V30} 字节,或 01 03(v3.1)配 {FDG_LEN_V31} 字节"
            ),
        )),
    }
}

/// 按笔记 06 §2 重构出厂默认 LED blob(gradient、speed/brightness 50、
/// 4 组、每组蓝/红/绿):`.fdgprofile` 不含灯效数据,补齐 v1 dump 的
/// LED 段只能用文档足以构造的出厂值,不猜其他内容。
fn factory_led_blob() -> [u8; LED_BLOB_LEN] {
    LedEffect {
        mode: LedMode::Gradient,
        colors: vec![
            Rgb::from_percent(0, 0, 100),
            Rgb::from_percent(100, 0, 0),
            Rgb::from_percent(0, 100, 0),
        ],
        speed: DEFAULT_SPEED,
        brightness: DEFAULT_BRIGHTNESS,
    }
    .to_blob()
    .expect("出厂默认参数在文档约束内,编码必然成功")
}

/// 一次成功导出的结果。
#[derive(Debug)]
pub struct FdgExport {
    /// `.fdgprofile` 文件字节(= dump 的 config 段原始字节)。
    pub fdg_bytes: Vec<u8>,
    /// config blob 字节数(790 = v3.0、840 = v3.1)。
    pub config_len: usize,
    /// dump 记录的槽位(仅用于输出摘要)。
    pub slot: u8,
}

/// 从一份 v1 `.ap4dump` 导出 `.fdgprofile`:取出 offset 30 起、按头内
/// `config_len` 长度的 config 段——它就是原始 blob 本身(docs/dump-format.md
/// 的 `.fdgprofile` 兼容通路),不需要二次解析。
pub fn export_fdg_from_dump(dump: &[u8]) -> io::Result<FdgExport> {
    let header = parse_dump_header(dump)?;
    Ok(FdgExport {
        fdg_bytes: dump[DUMP_HEADER_LEN..DUMP_HEADER_LEN + header.config_len].to_vec(),
        config_len: header.config_len,
        slot: header.slot,
    })
}

/// v1 dump 头部的结构化读取结果。
struct DumpHeader {
    slot: u8,
    config_len: usize,
    #[allow(dead_code)] // 校验用;取段时由调用方按 config_len 切
    led_len: usize,
}

/// 读取并校验 v1 dump 头(docs/dump-format.md 读取端必校验项 1–3):
/// magic 与格式版本、总长与头声明一致、config/LED 长度只在已知值内
/// (config 790/840、LED 500)——长度异常按损坏文件拒绝,不猜。
fn parse_dump_header(dump: &[u8]) -> io::Result<DumpHeader> {
    if dump.len() < DUMP_HEADER_LEN {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "不是 .ap4dump:文件 {} 字节,连 {} 字节头部都不够",
                dump.len(),
                DUMP_HEADER_LEN
            ),
        ));
    }
    if dump[..8] != DUMP_MAGIC {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "不是 .ap4dump:magic {:02x?},期望 {:02x?}({})",
                &dump[..8],
                DUMP_MAGIC,
                "APX4DUMP"
            ),
        ));
    }
    let format_ver = u16::from_le_bytes([dump[8], dump[9]]);
    if format_ver != DUMP_FORMAT_VERSION {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "不支持的 .ap4dump 格式版本 {format_ver}(本工具只认版本 {DUMP_FORMAT_VERSION})"
            ),
        ));
    }
    let u16_at = |at: usize| u16::from_le_bytes([dump[at], dump[at + 1]]) as usize;
    let config_len = u16_at(26);
    let led_len = u16_at(28);
    if dump[DUMP_HEADER_LEN..].len() != config_len + led_len {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                ".ap4dump 长度不符:文件头声明 config {config_len} + LED {led_len} 字节,\
                 实际数据段 {} 字节",
                dump[DUMP_HEADER_LEN..].len()
            ),
        ));
    }
    if config_len != FDG_LEN_V30 && config_len != FDG_LEN_V31 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                ".ap4dump 的 config 长度 {config_len} 不在已知值({FDG_LEN_V30}/{FDG_LEN_V31}),按损坏文件拒绝"
            ),
        ));
    }
    if led_len != LED_BLOB_LEN {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(".ap4dump 的 LED 长度 {led_len} 不是 {LED_BLOB_LEN},按损坏文件拒绝"),
        ));
    }
    Ok(DumpHeader {
        slot: dump[10],
        config_len,
        led_len,
    })
}
