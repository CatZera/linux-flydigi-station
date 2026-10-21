//! `.ap4dump` 备份文件的格式编解码(工单 12 restore / 工单 13 互导的
//! 地基)。本模块只关心字节布局:编码(设备读出的 blob + 元数据 →
//! 文件字节)与解析(文件字节 → 校验后的 [`DumpFile`]),不碰设备、
//! 不碰 CLI。
//!
//! 格式成文于 docs/dump-format.md,此处为权威实现;多字节整数一律 LE:
//!
//! ```text
//! offset  size  field
//! 0       8     magic "APX4DUMP"
//! 8       2     格式版本(当前 1)
//! 10      1     slot(导出的 cfgId)
//! 11      1     device_type(DeviceType,84 = Apex 4)
//! 12      4     mac(236 应答原始 4 字节)
//! 16      2     firmware(236 应答原始两字节)
//! 18      8     dump 时间,unix 秒(u64)
//! 26      2     config blob 长度
//! 28      2     LED blob 长度
//! 30      ..    config blob 原始字节
//! ..      ..    LED blob 原始字节
//! ```

use lfd_station_protocol::command::DeviceInfo;

/// dump 文件魔数 `"APX4DUMP"`。
pub const DUMP_MAGIC: [u8; 8] = *b"APX4DUMP";

/// dump 文件格式版本。
pub const DUMP_FORMAT_VERSION: u16 = 1;

/// dump 文件固定头部长度。
pub const DUMP_HEADER_LEN: usize = 30;

/// 一次成功导出的结果。
pub struct ConfigDump {
    /// 完整备份文件字节,可直接写盘。
    pub file_bytes: Vec<u8>,
    /// 建议文件名(含槽号与时间戳,不覆盖旧备份)。
    pub file_name: String,
    /// config blob 字节数(790 = v3.0、840 = v3.1)。
    pub config_len: usize,
    /// LED blob 字节数(V2.0 固定 500)。
    pub led_len: usize,
}

/// 按成文格式编码备份文件(布局见本节开头的表)。
pub(crate) fn encode_dump_file(
    info: &DeviceInfo,
    cfg_id: u8,
    dumped_at_unix: u64,
    config: &[u8],
    led: &[u8],
) -> Vec<u8> {
    let mut out = Vec::with_capacity(DUMP_HEADER_LEN + config.len() + led.len());
    out.extend_from_slice(&DUMP_MAGIC);
    out.extend_from_slice(&DUMP_FORMAT_VERSION.to_le_bytes());
    out.push(cfg_id);
    out.push(info.device_type);
    out.extend_from_slice(&info.mac);
    out.extend_from_slice(&info.firmware);
    out.extend_from_slice(&dumped_at_unix.to_le_bytes());
    out.extend_from_slice(&(config.len() as u16).to_le_bytes());
    out.extend_from_slice(&(led.len() as u16).to_le_bytes());
    out.extend_from_slice(config);
    out.extend_from_slice(led);
    out
}

/// 解析出的一份备份文件内容(restore 的目标状态)。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DumpFile {
    /// 导出时的槽位(0–3 = 手柄配置档,4–7 = NS 模式 profile)。
    pub slot: u8,
    /// DeviceType(84 = Apex 4)。
    pub device_type: u8,
    /// 05 EC 应答原始 4 字节。
    pub mac: [u8; 4],
    /// 05 EC 应答原始两字节。
    pub firmware: [u8; 2],
    /// dump 时间(unix 秒)。
    pub dumped_at_unix: u64,
    /// config blob 原始字节(按头内长度,790 = v3.0、840 = v3.1)。
    pub config_blob: Vec<u8>,
    /// LED blob 原始字节(V2.0 固定 500)。
    pub led_blob: Vec<u8>,
}

/// 解析 `.ap4dump` 备份文件(restore/工单 13 互导的读取端)。
///
/// 按 docs/dump-format.md "读取端必须校验的项"逐项校验:magic 与
/// 版本、总长 == 30 + config_len + led_len、长度合理性(config 790 或
/// 840、LED 500)。任何一项不符都按损坏文件拒绝(人话错误),不猜、
/// 不截断。blob 按头内长度取数,**不写死 790/500**(v3.1 固件 840/84 包)。
pub fn parse_dump_file(bytes: &[u8]) -> Result<DumpFile, String> {
    if bytes.len() < DUMP_HEADER_LEN {
        return Err(format!(
            "备份文件太短(至少 {DUMP_HEADER_LEN} 字节的头,实际 {} 字节)",
            bytes.len()
        ));
    }
    if bytes[..8] != DUMP_MAGIC {
        return Err("不是 .ap4dump 备份文件(magic 不是 APX4DUMP)".to_string());
    }
    let format_ver = u16::from_le_bytes([bytes[8], bytes[9]]);
    if format_ver != DUMP_FORMAT_VERSION {
        return Err(format!(
            "不支持的备份格式版本 {format_ver}(当前支持 {DUMP_FORMAT_VERSION},见 docs/dump-format.md)"
        ));
    }
    let config_len = u16::from_le_bytes([bytes[26], bytes[27]]) as usize;
    let led_len = u16::from_le_bytes([bytes[28], bytes[29]]) as usize;
    if config_len != 790 && config_len != 840 {
        return Err(format!(
            "备份文件的 config blob 长度异常:{config_len} 字节(合法值 790 = v3.0 或 840 = v3.1)"
        ));
    }
    if led_len != 500 {
        return Err(format!(
            "备份文件的 LED blob 长度异常:{led_len} 字节(合法值 500 = V2.0)"
        ));
    }
    let expected_len = DUMP_HEADER_LEN + config_len + led_len;
    if bytes.len() != expected_len {
        return Err(format!(
            "备份文件长度与头不符:文件 {} 字节,头声明 {}({DUMP_HEADER_LEN} + {config_len} + {led_len})",
            bytes.len(),
            expected_len
        ));
    }
    Ok(DumpFile {
        slot: bytes[10],
        device_type: bytes[11],
        mac: [bytes[12], bytes[13], bytes[14], bytes[15]],
        firmware: [bytes[16], bytes[17]],
        dumped_at_unix: u64::from_le_bytes(bytes[18..26].try_into().expect("头内 8 字节")),
        config_blob: bytes[30..30 + config_len].to_vec(),
        led_blob: bytes[30 + config_len..].to_vec(),
    })
}
