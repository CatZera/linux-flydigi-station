//! `apex4ctl config` 子命令:配置档(config blob + LED blob)的读路径
//! 与备份文件(dump)。
//!
//! 传输事实(笔记 06 §1/§4):读 = 一条命令换一串 parcel 应答——
//! config `05 EB <cfgId>`(790 B = 79 parcel)、LED `05 E5 <cfgId>`
//! (500 B = 50 parcel);判据 = byte 15 回显 + `r[3]` 序号,10 B 数据
//! 在 `r[5..14]`。
//!
//! 读期间三个已测陷阱的防护(笔记 06 §5、笔记 07 §8):
//! 1. 尾随 parcel:每次 blob 读收尾时等 30 ms 再排空输入队列
//!    ([`CommandTransport::drain_pending`])——保证下一次读开读时队列里
//!    没有上一次的同回显残留(参考实现"读前排空"的等价承担方式:
//!    真机应答只在本命令之后到达,收尾排空已覆盖间隔);
//! 2. LED 读后紧接同 id 的 config 读会返回上一次的 config——dump 的
//!    读序固定为 config 先、LED 后,避开该陷阱;
//! 3. 游标 ≠ 激活槽:读只按调用方指定的槽进行,不碰激活状态。

use std::io;
use std::time::Duration;

use apex4_protocol::blob::{
    CMD_READ_CONFIG_BLOB, CMD_READ_LED_BLOB, CONFIG_DATA_VERSION_OFFSET, LED_BLOB_PARCELS,
    PARCEL_PAYLOAD_LEN, ParcelAssembler, encode_config_parcel, encode_config_write_start,
    parse_blob_parcel,
};
use apex4_protocol::command::{
    CMD_FLASH, CMD_GET_DEVICE_INFO, DeviceInfo, FLASH_SUB_RANDOM_ID, FLASH_SUB_SAVE,
    encode_command_frame, parse_device_info, parse_random_id,
};
use apex4_protocol::led::{LED_PARCEL_LEN, encode_led_parcel, encode_led_write_start};

use crate::blob_write::write_blob_parcels;
use crate::transport::CommandTransport;

/// 最后一个 parcel 到达后、再次排空输入队列前的等待窗口。
/// 尾随 parcel 在真机上滞后到达(笔记 07 §8 陷阱 1),参考实现同样
/// 等待 30 ms 后丢弃残留。
const TRAILING_PARCEL_WINDOW: Duration = Duration::from_millis(30);

/// 读 config blob:发一条 `05 EB <cfgId>`,收齐 parcel 流并拼装。
///
/// 包数按首 parcel 头推导(v3.0 → 79、v3.1 → 84、未知退回 packageCount),
/// 不写死;序号 0-based/1-based 两种口径都接受(连续覆盖即可)。
pub fn read_config_blob(transport: &mut dyn CommandTransport, cfg_id: u8) -> io::Result<Vec<u8>> {
    read_blob_stream(transport, CMD_READ_CONFIG_BLOB, cfg_id, None)
}

/// 读 LED blob:发一条 `05 E5 <cfgId>`,收齐 50 个 parcel(500 B)。
///
/// LED blob(V2.0)长度固定 500 B;V3.0 可变长布局未在 k2 上出现
/// (笔记 06 §2),按固定 50 包处理。
pub fn read_led_blob(transport: &mut dyn CommandTransport, cfg_id: u8) -> io::Result<Vec<u8>> {
    read_blob_stream(transport, CMD_READ_LED_BLOB, cfg_id, Some(LED_BLOB_PARCELS))
}

/// parcel 流读循环:`expected = None` 时(config)包数按首 parcel 头推导,
/// `Some(n)` 时(LED)包数固定。
fn read_blob_stream(
    transport: &mut dyn CommandTransport,
    cmd: u8,
    cfg_id: u8,
    fixed_expected: Option<usize>,
) -> io::Result<Vec<u8>> {
    // 一条命令换一串应答:首条经 transact,其余经 wait_reply。
    // 注意开读前不排空:真机上设备的应答只在本命令之后到达,排空动作
    // 由上一次读的收尾(最后 parcel 后等 30 ms 再排)承担,保证任何
    // 时刻开读,队列里都没有上一次的同回显残留 parcel。
    let first = transport.transact(&encode_command_frame(cmd, &[cfg_id]))?;
    let first = parse_blob_parcel(&first, cmd).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("命令 {cmd:#04x} 的应答不是 parcel 形态(回显或帧长不对)"),
        )
    })?;

    let mut asm = ParcelAssembler::new();
    asm.add(first).map_err(parcel_conflict_error)?;

    // 包数:LED 固定;config 每收一个 parcel 重推一次(0 号 parcel 到达
    // 前可能只有 1 号给的临时值,到达后自动升级为权威值)
    let mut expected = match fixed_expected {
        Some(fixed) => Some(fixed),
        None => asm.expected_config_parcels(),
    };
    loop {
        if let Some(exp) = expected {
            if asm.is_complete(exp) {
                break;
            }
            fail_if_overrun(&asm, exp)?;
        }
        let reply = transport.wait_reply(cmd)?;
        add_reply(&mut asm, &reply, cmd)?;
        if fixed_expected.is_none() {
            expected = asm.expected_config_parcels();
        }
    }
    let blob = asm
        .assemble(expected.expect("能判定完整就必有包数"))
        .expect("is_complete 之后 assemble 必然成功");

    // 陷阱 1 防护:真机上尾随 parcel 在最后应答后仍可能到一两条,
    // 等一个窗口再排空,免得污染下一次读
    std::thread::sleep(TRAILING_PARCEL_WINDOW);
    transport.drain_pending();

    Ok(blob)
}

/// 把一条 parcel 应答记入组装器;帧形态不对或序号冲突都是协议错误。
fn add_reply(asm: &mut ParcelAssembler, reply: &[u8], cmd: u8) -> io::Result<()> {
    let parcel = parse_blob_parcel(reply, cmd).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("命令 {cmd:#04x} 的应答不是 parcel 形态(回显或帧长不对)"),
        )
    })?;
    asm.add(parcel).map_err(parcel_conflict_error)
}

/// 序号覆盖已不可能收敛到 expected 个连续包时立刻报错,不等超时。
fn fail_if_overrun(asm: &ParcelAssembler, expected: usize) -> io::Result<()> {
    if asm.len() > expected {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "parcel 数超出预期 {expected}(收到 {} 个不同序号)",
                asm.len()
            ),
        ));
    }
    Ok(())
}

fn parcel_conflict_error(conflict: apex4_protocol::blob::ParcelConflict) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, conflict.to_string())
}

// ---- dump 备份文件(工单 12 restore / 工单 13 .fdgprofile 的地基) ----
//
// 格式成文于 docs/dump-format.md,此处为权威实现;多字节整数一律 LE:
//
// ```text
// offset  size  field
// 0       8     magic "APX4DUMP"
// 8       2     格式版本(当前 1)
// 10      1     slot(导出的 cfgId)
// 11      1     device_type(DeviceType,84 = Apex 4)
// 12      4     mac(236 应答原始 4 字节)
// 16      2     firmware(236 应答原始两字节)
// 18      8     dump 时间,unix 秒(u64)
// 26      2     config blob 长度
// 28      2     LED blob 长度
// 30      ..    config blob 原始字节
// ..      ..    LED blob 原始字节
// ```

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

/// 执行 `config dump`:读设备信息(元数据)、config blob、LED blob,
/// 编码成备份文件字节。
///
/// 读序固定 info → config → LED:config 先于 LED,避开"LED 读后紧接
/// 同 id 的 config 读返回上一次 config"的陷阱(笔记 06 §5)。
/// `dumped_at_unix` 由调用方注入(SystemTime),保证同状态同时间两次
/// 导出逐字节一致。
pub fn run_config_dump(
    transport: &mut dyn CommandTransport,
    cfg_id: u8,
    dumped_at_unix: u64,
) -> io::Result<ConfigDump> {
    let info = read_device_info(transport)?;
    let config = read_config_blob(transport, cfg_id)?;
    let led = read_led_blob(transport, cfg_id)?;

    let file_bytes = encode_dump_file(&info, cfg_id, dumped_at_unix, &config, &led);
    let file_name = format!("apex4-config-slot{cfg_id}-{dumped_at_unix}.ap4dump");
    Ok(ConfigDump {
        file_bytes,
        file_name,
        config_len: config.len(),
        led_len: led.len(),
    })
}

/// 读设备信息(05 EC):dump 元数据的设备/固件来源。
fn read_device_info(transport: &mut dyn CommandTransport) -> io::Result<DeviceInfo> {
    let reply = transport.transact(&encode_command_frame(CMD_GET_DEVICE_INFO, &[]))?;
    parse_device_info(&reply).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "设备信息应答无法解析(回显不是 236 或帧形态不对)",
        )
    })
}

/// 按成文格式编码备份文件(布局见本节开头的表)。
fn encode_dump_file(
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

// ---------------------------------------------------------------------------
// restore 前的 diff(工单 12):当前(设备)vs 目标(备份)。
// ---------------------------------------------------------------------------

/// 渲染 diff 时最多展示的差异偏移数(其余只给计数,不刷屏)。
const DIFF_SAMPLE_LIMIT: usize = 8;

/// config blob 内标题字段偏移(UTF-16LE,20 字节;笔记 06 §3.2)。
const CONFIG_TITLE_OFFSET: usize = 770;

/// LED blob 内 mode 字节偏移(笔记 06 §2)。
const LED_MODE_OFFSET: usize = 8;

/// 一次 restore 的当前 vs 目标差异。
///
/// config 比较忽略 dataVersion(225..226)——保存到 flash 时固件会改写
/// 该字段(笔记 06 §3.3),它不是配置内容;LED 全量比较。长度不符
/// (v3.0 790 vs v3.1 840)是**布局版本冲突**:硬拒绝,`--yes` 不放行。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoreDiff {
    /// config 差异字节数(不含 dataVersion;长度不符时无意义,置 0)。
    pub config_diff_bytes: usize,
    /// LED 差异字节数。
    pub led_diff_bytes: usize,
    /// config 长度冲突(设备长度,备份长度);None = 长度一致。
    pub config_len_mismatch: Option<(usize, usize)>,
    rendered: String,
}

impl RestoreDiff {
    /// 比较当前(设备)与目标(备份)的两组 blob 并渲染差异报告。
    pub fn compare(
        current_config: &[u8],
        target_config: &[u8],
        current_led: &[u8],
        target_led: &[u8],
    ) -> Self {
        let config_len_mismatch = (current_config.len() != target_config.len())
            .then_some((current_config.len(), target_config.len()));

        // config:逐字节比(跳过 dataVersion 两字节)
        let mut config_diff_bytes = 0;
        let mut config_samples: Vec<usize> = Vec::new();
        let data_version = CONFIG_DATA_VERSION_OFFSET..CONFIG_DATA_VERSION_OFFSET + 2;
        for (offset, (now, want)) in current_config.iter().zip(target_config).enumerate() {
            if data_version.contains(&offset) || now == want {
                continue;
            }
            config_diff_bytes += 1;
            if config_samples.len() < DIFF_SAMPLE_LIMIT {
                config_samples.push(offset);
            }
        }

        // LED:全量逐字节比
        let mut led_diff_bytes = 0;
        let mut led_samples: Vec<usize> = Vec::new();
        for (offset, (now, want)) in current_led.iter().zip(target_led).enumerate() {
            if now != want {
                led_diff_bytes += 1;
                if led_samples.len() < DIFF_SAMPLE_LIMIT {
                    led_samples.push(offset);
                }
            }
        }

        let rendered = render_diff(
            current_config,
            target_config,
            current_led,
            target_led,
            config_len_mismatch,
            config_diff_bytes,
            &config_samples,
            led_diff_bytes,
            &led_samples,
        );

        Self {
            config_diff_bytes,
            led_diff_bytes,
            config_len_mismatch,
            rendered,
        }
    }

    /// 当前与目标是否完全一致(无写入必要)。
    pub fn is_noop(&self) -> bool {
        self.config_len_mismatch.is_none()
            && self.config_diff_bytes == 0
            && self.led_diff_bytes == 0
    }

    /// 渲染好的多行差异报告(调用方直接打印)。
    pub fn rendered(&self) -> &str {
        &self.rendered
    }
}

/// 渲染差异报告:config 一节 + LED 一节,给出计数、样例偏移与可解码的
/// 语义字段(标题、灯效模式)。
#[allow(clippy::too_many_arguments)]
fn render_diff(
    current_config: &[u8],
    target_config: &[u8],
    current_led: &[u8],
    target_led: &[u8],
    config_len_mismatch: Option<(usize, usize)>,
    config_diff_bytes: usize,
    config_samples: &[usize],
    led_diff_bytes: usize,
    led_samples: &[usize],
) -> String {
    let mut out = String::new();

    match config_len_mismatch {
        Some((now, want)) => {
            out.push_str(&format!(
                "config blob:布局版本冲突——设备 {now} 字节、备份 {want} 字节(790 = v3.0、\
                 840 = v3.1,固件布局不同不能互写),拒绝写入。\n"
            ));
        }
        None => {
            if config_diff_bytes == 0 {
                out.push_str(&format!(
                    "config blob:一致({} 字节,已忽略 dataVersion 225..226——保存到 flash 时固件会改写该字段)。\n",
                    current_config.len()
                ));
            } else {
                out.push_str(&format!(
                    "config blob:{config_diff_bytes} 处字节差异(已忽略 dataVersion 225..226):\n"
                ));
                for &offset in config_samples {
                    out.push_str(&format!(
                        "  offset {offset}: {:#04x} → {:#04x}\n",
                        current_config[offset], target_config[offset]
                    ));
                }
                if config_diff_bytes > config_samples.len() {
                    out.push_str(&format!(
                        "  …(其余 {} 处略)\n",
                        config_diff_bytes - config_samples.len()
                    ));
                }
                let (now_title, want_title) =
                    (config_title(current_config), config_title(target_config));
                if now_title != want_title {
                    out.push_str(&format!("  标题:{now_title:?} → {want_title:?}\n"));
                }
            }
        }
    }

    if led_diff_bytes == 0 {
        out.push_str(&format!("LED blob:一致({} 字节)。\n", current_led.len()));
    } else {
        out.push_str(&format!("LED blob:{led_diff_bytes} 处字节差异:\n"));
        for &offset in led_samples {
            out.push_str(&format!(
                "  offset {offset}: {:#04x} → {:#04x}\n",
                current_led[offset], target_led[offset]
            ));
        }
        if led_diff_bytes > led_samples.len() {
            out.push_str(&format!(
                "  …(其余 {} 处略)\n",
                led_diff_bytes - led_samples.len()
            ));
        }
        if current_led.get(LED_MODE_OFFSET) != target_led.get(LED_MODE_OFFSET) {
            let now = led_mode_name(current_led[LED_MODE_OFFSET]);
            let want = led_mode_name(target_led[LED_MODE_OFFSET]);
            out.push_str(&format!("  灯效模式:{now} → {want}\n"));
        }
    }

    out
}

/// 解码 config blob 的标题(770..790,UTF-16LE;NUL 或 0xFFFF 填充截断)。
fn config_title(blob: &[u8]) -> String {
    if blob.len() < CONFIG_TITLE_OFFSET + 20 {
        return String::new();
    }
    let units = blob[CONFIG_TITLE_OFFSET..CONFIG_TITLE_OFFSET + 20]
        .chunks_exact(2)
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .take_while(|&unit| unit != 0 && unit != 0xffff);
    core::char::decode_utf16(units)
        .map(|unit| unit.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect()
}

/// LED mode 字节(blob[8])到人话名(笔记 06 §2 的模式表)。
fn led_mode_name(mode: u8) -> &'static str {
    match mode {
        1 => "Flow(k2 上不被支持,播放为呼吸)",
        2 => "呼吸",
        3 => "渐变",
        4 => "Feedback(Vader 4 专属)",
        5 => "恒亮",
        6 => "关灯",
        7 => "出厂灯效",
        _ => "未知模式",
    }
}

// ---------------------------------------------------------------------------
// restore 写路径(工单 12):diff 展示 → --yes 门禁 → config 写 +
// LED 写 → 提示 flash 保存(独立命令,二次确认)。
// ---------------------------------------------------------------------------

/// restore 可写的最大槽位(0–3 = 手柄配置档,4–7 = NS 模式 profile;
/// 与 dump 的槽位口径一致)。
pub const RESTORE_SLOT_MAX: u8 = 7;

/// 一次 `config restore` 请求。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoreRequest {
    /// 已解析的备份文件内容(目标状态)。
    pub dump: DumpFile,
    /// 目标槽(CLI 层已解析:默认 = dump.slot,`--slot` 覆盖)。
    pub slot: u8,
    /// 是否确认写入(危险分级:config 写 = 需确认,`--yes` 是这道门)。
    pub yes: bool,
    /// 基线恢复(恢复出厂)模式:k2 旧方言**没有**设备端恢复出厂命令
    /// (笔记 06 §6),本命令是把用户自备的出厂基线 dump 写回去;
    /// 仅影响文案与帮助语义,写路径与普通 restore 完全一致。
    pub factory: bool,
}

/// 执行 `config restore`:读当前 config + LED → diff 展示 →(有 `--yes`
/// 且存在差异时)写 config(`05 EA` + `05 22`)与 LED(`05 E7` +
/// `05 33`),返回渲染好的多行文本。
///
/// 门禁与硬拒绝:
/// - 无 `--yes`:只 diff 不写(输出明说);
/// - 当前与目标一致(忽略 dataVersion):`--yes` 也不写;
/// - 长度不符(v3.0 790 vs v3.1 840):布局版本冲突,**硬拒绝**
///   (`--yes` 不放行——这不是确认级别的问题,是固件布局不能互写)。
///
/// 写入**不落 flash**:断电/重启丢失;保存是独立的 `config save`
/// 命令(第二道确认),输出必须说清。
pub fn run_config_restore(
    transport: &mut dyn CommandTransport,
    request: &RestoreRequest,
) -> io::Result<String> {
    if request.slot > RESTORE_SLOT_MAX {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "槽位必须在 0–{RESTORE_SLOT_MAX}(0–3 = 手柄配置档,4–7 = NS 模式 profile),实际 {}",
                request.slot
            ),
        ));
    }

    // diff 读:当前 config、当前 LED(读序 config 先,避开"LED 读后
    // 同 id 的 config 读返回上一次"的陷阱,笔记 06 §5 陷阱 2)
    let current_config = read_config_blob(transport, request.slot)?;
    let current_led = read_led_blob(transport, request.slot)?;
    let diff = RestoreDiff::compare(
        &current_config,
        &request.dump.config_blob,
        &current_led,
        &request.dump.led_blob,
    );

    let mut out = String::new();
    if request.factory {
        out.push_str(&format!(
            "恢复出厂(基线回写):k2 旧方言无设备端恢复出厂命令,本操作是把出厂基线备份\
             (导出于 unix {})原样写回槽 {}。\n",
            request.dump.dumped_at_unix, request.slot
        ));
    } else {
        out.push_str(&format!(
            "目标:槽 {},备份导出于 unix {}\n",
            request.slot, request.dump.dumped_at_unix
        ));
    }
    out.push_str("当前 vs 备份差异:\n");
    out.push_str(diff.rendered());

    if let Some((now, want)) = diff.config_len_mismatch {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "布局版本冲突:设备 config blob {now} 字节、备份 {want} 字节\
                 (790 = v3.0、840 = v3.1,固件布局不同不能互写)——拒绝写入,\
                 即使 --yes 也不放行"
            ),
        ));
    }

    if !request.yes {
        out.push_str(
            "未写入:以上差异仅展示。确认后加 --yes 才会把备份写入\
             (危险分级:config 写 = 需确认)。\n",
        );
        return Ok(out);
    }
    if diff.is_noop() {
        out.push_str("当前配置与备份一致,无需写入。\n");
        return Ok(out);
    }

    // 写 config,再写 LED(DInput 通道;config→LED 的顺序与 Space Station
    // 一致,XInput 的"写 config 等 500 ms 再写 LED"quirk 不在本通道)。
    write_config_blob(transport, request.slot, &request.dump.config_blob)?;
    write_led_blob(transport, request.slot, &request.dump.led_blob)?;

    out.push_str(&format!(
        "已写入槽 {}:config blob({} 块)+ LED blob({} 块),ack 序列核对通过。\n\
         注意:写入尚未保存到 flash——**断电/重启后本次恢复会丢失**;确认生效后\
         执行 apex4ctl config save --yes 保存到 flash(第二道确认)。\n",
        request.slot,
        request.dump.config_blob.len().div_ceil(PARCEL_PAYLOAD_LEN),
        request.dump.led_blob.len() / LED_PARCEL_LEN,
    ));
    Ok(out)
}

/// 整写 config blob:`05 EA <N> A0 <cfgId>` + N × `05 22 <10 B> A0 <idx>`
/// (笔记 06 §4;N 按 blob 长度推导,790 → 79、840 → 84,不写死)。
pub fn write_config_blob(
    transport: &mut dyn CommandTransport,
    cfg_id: u8,
    blob: &[u8],
) -> io::Result<()> {
    let total = blob.len().div_ceil(PARCEL_PAYLOAD_LEN);
    let parcels = blob
        .chunks_exact(PARCEL_PAYLOAD_LEN)
        .enumerate()
        .map(|(index, chunk)| {
            let mut data = [0u8; PARCEL_PAYLOAD_LEN];
            data.copy_from_slice(chunk);
            encode_config_parcel(index as u8, &data)
        });
    write_blob_parcels(
        transport,
        "config 写",
        encode_config_write_start(total as u8, cfg_id),
        parcels,
    )
}

/// 整写 LED blob:复用工单 10 的写路径(`05 E7 <cfgId> <N>` +
/// 50 × `05 33 <10 B> A0 <idx>`),restore 原样写回备份的 500 B。
pub fn write_led_blob(
    transport: &mut dyn CommandTransport,
    cfg_id: u8,
    blob: &[u8],
) -> io::Result<()> {
    let total = blob.len() / LED_PARCEL_LEN;
    let parcels = blob
        .chunks_exact(LED_PARCEL_LEN)
        .enumerate()
        .map(|(index, chunk)| {
            let mut data = [0u8; LED_PARCEL_LEN];
            data.copy_from_slice(chunk);
            encode_led_parcel(index as u8, &data)
        });
    write_blob_parcels(
        transport,
        "LED 写",
        encode_led_write_start(cfg_id, total as u8),
        parcels,
    )
}

// ---------------------------------------------------------------------------
// 保存到 flash(工单 12):`05 50 02` 查随机 id → `05 50 03 <hi> <lo>`。
// ---------------------------------------------------------------------------

/// `05 50 03` 应答里成功标志所在偏移(`r[5]==1` 成功;笔记 06 §4)。
const FLASH_SAVE_STATUS_OFFSET: usize = 5;

/// 执行 `config save`(保存到 flash):查当前槽的随机 id(即 config
/// blob 的 dataVersion),发 `05 50 03 <hi> <lo>`(id = 随机 id + 1,
/// **BE 主机侧约定**——固件只回显两字节,字节序由主机自洽,笔记 08 #10),
/// 等应答 `r[5]==1`。
///
/// 危险分级:flash 保存 = **二次确认**——第一道确认是写入
/// (restore/led)时的 `--yes`,本命令的 `--yes` 是二次确认(第二道、最终)。
/// 无 `--yes` 只解释语义,不发任何字节:**不保存则断电/重启丢失**。
pub fn run_config_save(
    transport: &mut dyn CommandTransport,
    slot: u8,
    yes: bool,
) -> io::Result<String> {
    if !yes {
        return Ok(
            "尚未保存到 flash:当前写入的配置(config + LED)在**断电/重启后会丢失**。\n\
             这是二次确认(第二道,第一道是写入时的 --yes):要把当前配置固化进 flash,\
             请执行 apex4ctl config save --yes。\n\
             保存动作会改写 config blob 的 dataVersion(225..226),属预期行为。"
                .to_string(),
        );
    }

    // 查随机 id:05 50 02 <slot> → payload [50, 02, hi, lo, slot] 在 r[3..]
    let reply = transport.transact_payload_echo(
        &encode_command_frame(CMD_FLASH, &[FLASH_SUB_RANDOM_ID, slot]),
        &[CMD_FLASH, FLASH_SUB_RANDOM_ID],
    )?;
    let (hi, lo) = parse_random_id(&reply).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "随机 id 应答无法解析(payload 回显不是 50 02 或帧形态不对)",
        )
    })?;

    // id = 随机 id + 1(u16 回绕,BE 拆回两字节)
    let id = (u16::from_be_bytes([hi, lo])).wrapping_add(1);
    let [save_hi, save_lo] = id.to_be_bytes();

    let reply = transport.transact_payload_echo(
        &encode_command_frame(CMD_FLASH, &[FLASH_SUB_SAVE, save_hi, save_lo]),
        &[CMD_FLASH, FLASH_SUB_SAVE],
    )?;
    if reply[FLASH_SAVE_STATUS_OFFSET] != 1 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "保存到 flash 失败:应答状态字节 r[5] = {:#04x}(期望 0x01)",
                reply[FLASH_SAVE_STATUS_OFFSET]
            ),
        ));
    }

    Ok(format!(
        "已保存到 flash(随机 id {hi:02x}{lo:02x} → 保存 id {save_hi:02x}{save_lo:02x},\
         BE 主机侧约定)。\n当前配置(config + LED)自此断电/重启后保持。"
    ))
}

// ---------------------------------------------------------------------------
// CLI 参数解析、文件装载与帮助(工单 12)。
// ---------------------------------------------------------------------------

/// `apex4ctl config restore` 的参数(文件装载前)。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoreArgs {
    /// 备份文件路径(普通 restore = 任意备份;--factory = 出厂基线)。
    pub path: std::path::PathBuf,
    /// `--slot` 覆盖(缺省 = 备份头内的槽)。
    pub slot: Option<u8>,
    /// `--yes`:确认写入(config 写 = 需确认这道门)。
    pub yes: bool,
    /// `--factory`:基线恢复(恢复出厂)语义。
    pub factory: bool,
}

/// `apex4ctl config save` 的参数。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveArgs {
    /// 目标槽(缺省 0;与 dump 的口径一致 0–7)。
    pub slot: u8,
    /// `--yes`:二次确认(第二道,第一道是写入时的 --yes)。
    pub yes: bool,
}

/// 解析 `apex4ctl config restore` 的参数(不含子命令名)。
///
/// 形态:`restore [--factory] <文件> [--slot 0-7] [--yes]`。
/// `--factory` 同样要求文件——k2 无设备端恢复出厂命令,基线必须由
/// 用户自备(首次拿到新手柄时 `config dump` 一份作为出厂基线)。
pub fn parse_restore_args(args: &[String]) -> Result<RestoreArgs, String> {
    let mut path: Option<String> = None;
    let mut slot: Option<u8> = None;
    let mut yes = false;
    let mut factory = false;

    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let name = arg.as_str();
        match name {
            "--yes" => yes = true,
            "--factory" => factory = true,
            "--slot" => {
                let value = iter
                    .next()
                    .map(String::as_str)
                    .ok_or("选项 --slot 缺少参数值")?;
                let parsed: i64 = value
                    .parse()
                    .map_err(|_| format!("槽位需要整数,实际 {value:?}"))?;
                if !(0..=i64::from(RESTORE_SLOT_MAX)).contains(&parsed) {
                    return Err(format!(
                        "槽位必须在 0–{RESTORE_SLOT_MAX}(0–3 = 手柄配置档,4–7 = NS 模式 profile),实际 {value}"
                    ));
                }
                slot = Some(parsed as u8);
            }
            other if other.starts_with("--") => {
                return Err(format!("未知选项:{other}(见 apex4ctl config --help)"));
            }
            other => {
                if path.is_some() {
                    return Err(format!("只需要一个备份文件参数,多余的是 {other:?}"));
                }
                path = Some(other.to_string());
            }
        }
    }

    let path = match path {
        Some(path) => std::path::PathBuf::from(path),
        None if factory => {
            return Err(
                "恢复出厂需要出厂基线文件:k2 旧方言无设备端恢复出厂命令,本命令只能把\
                 基线备份写回——请先在拿到新手柄时执行 apex4ctl config dump 导出一份\
                 作为出厂基线,再 config restore --factory <基线文件> --yes"
                    .to_string(),
            );
        }
        None => {
            return Err(
                "缺少备份文件:restore <文件.ap4dump>(由 apex4ctl config dump 导出)".to_string(),
            );
        }
    };
    Ok(RestoreArgs {
        path,
        slot,
        yes,
        factory,
    })
}

/// 解析 `apex4ctl config save` 的参数(不含子命令名)。
pub fn parse_save_args(args: &[String]) -> Result<SaveArgs, String> {
    let mut slot: u8 = 0;
    let mut yes = false;

    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let name = arg.as_str();
        match name {
            "--yes" => yes = true,
            "--slot" => {
                let value = iter
                    .next()
                    .map(String::as_str)
                    .ok_or("选项 --slot 缺少参数值")?;
                let parsed: i64 = value
                    .parse()
                    .map_err(|_| format!("槽位需要整数,实际 {value:?}"))?;
                if !(0..=i64::from(RESTORE_SLOT_MAX)).contains(&parsed) {
                    return Err(format!("槽位必须在 0–{RESTORE_SLOT_MAX},实际 {value}"));
                }
                slot = parsed as u8;
            }
            other if other.starts_with("--") => {
                return Err(format!("未知选项:{other}(见 apex4ctl config --help)"));
            }
            other => return Err(format!("save 不接受位置参数:{other:?}")),
        }
    }
    Ok(SaveArgs { slot, yes })
}

/// 读盘 + 解析备份文件,装配成完整的 restore 请求(槽位缺省取备份头)。
///
/// `--factory` 的文件缺失有专属报错:基线不是可选的,没有基线就没有
/// "恢复出厂"这回事(不虚构设备端命令,笔记 06 §6)。
pub fn load_restore_file(args: &RestoreArgs) -> Result<RestoreRequest, String> {
    let bytes = std::fs::read(&args.path).map_err(|e| {
        if args.factory {
            format!(
                "读不出出厂基线文件 {}:{e}。\nk2 旧方言无设备端恢复出厂命令,恢复出厂\
                 只能基线回写——请在拿到新手柄时先执行 apex4ctl config dump 导出基线",
                args.path.display()
            )
        } else {
            format!("无法读取备份文件 {}:{e}", args.path.display())
        }
    })?;
    let dump = parse_dump_file(&bytes)?;
    Ok(RestoreRequest {
        slot: args.slot.unwrap_or(dump.slot),
        yes: args.yes,
        factory: args.factory,
        dump,
    })
}

/// `apex4ctl config` 的帮助文案(危险分级:config 写 = 需确认,
/// flash 保存 = 二次确认;恢复出厂 = 基线回写,无设备端命令)。
pub fn config_usage() -> String {
    "用法:apex4ctl config <子命令>

子命令:
  dump [槽位] [文件]
                 导出配置档备份(790B config + 500B LED + 元数据,格式见
                 docs/dump-format.md)。槽位 0–3 = 手柄配置档、4–7 = NS 模式,
                 默认 0。纯读,无风险。建议:拿到新手柄先 dump 一份留作出厂基线。
  restore [--factory] <文件> [--slot 0-7] [--yes]
                 恢复配置:先读当前配置并与备份 diff 展示,加 --yes 才写入
                 (危险分级:config 写 = 需确认);无 --yes 只看差异不写。
                 布局冲突(v3.0/v3.1)硬拒绝。写入后断电丢失,需另行 save。
  --factory      恢复出厂 = 基线回写:k2 旧方言无设备端恢复出厂命令,
                 本操作把出厂基线备份(自备,先 config dump)原样写回。
  save [--slot 0-7] [--yes]
                 保存到 flash(05 50 03):把最近写入的 config + LED 固化,
                 断电/重启后保持。危险分级:flash 保存 = 二次确认——
                 第一道是写入时的 --yes,本命令的 --yes 是第二道(最终);
                 不保存则断电丢失。
  import-fdg <.fdgprofile 文件> [槽位] [输出文件]
                 把 mac/Windows 社区分享的 .fdgprofile(原始 config blob
                 本身)包成可 restore 的 .ap4dump。长度按头识别
                 (v3.0 = 790B、v3.1 = 840B),与头不符按损坏文件拒绝。
                 纯文件转换,手柄不必在位。限制:.fdgprofile 不含灯效数据,
                 生成的备份档 LED 段为出厂默认渐变(restore 后该槽灯效回到
                 出厂状态);mac/固件元数据记 0;仅支持 Apex 4 配置档。
  export-fdg <.ap4dump 文件> [输出文件]
                 取出备份档 offset 30 起的 config blob,存为 .fdgprofile
                 (原始 blob,无包装),与 mac 项目(飞智空间站 macOS 移植)
                 的格式互认。纯文件转换,手柄不必在位。"
        .to_string()
}
