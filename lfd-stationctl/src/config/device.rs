//! `config` 的设备编排与 CLI 展示层:备份导出、restore diff 渲染与 flash 保存。
//!
//! 底层 790B/500B blob 读写与 flash 保存事务已下沉到
//! `lfd_station_device::config_slot`;这里保留 CLI 层的 `run_config_dump`、
//! `RestoreDiff`、`run_config_restore` 与 `run_config_save` 文案包装。

use std::io;

use lfd_station_device::config_slot::save_slot_to_flash;
pub use lfd_station_device::config_slot::{
    read_config_blob, read_led_blob, write_config_blob, write_led_blob,
};
use lfd_station_device::transport::CommandTransport;
use lfd_station_protocol::blob::CONFIG_DATA_VERSION_OFFSET;
use lfd_station_protocol::command::{CMD_GET_DEVICE_INFO, DeviceInfo, encode_command_frame, parse_device_info};
use lfd_station_protocol::led::led_mode_name;
use lfd_station_protocol::profile::ProfileTitle;

use super::dump_file::{ConfigDump, DumpFile, encode_dump_file};

/// 执行 `config dump`:读设备信息(元数据)、config blob、LED blob,
/// 编码成备份文件字节(读序固定 info → config → LED)。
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

fn read_device_info(transport: &mut dyn CommandTransport) -> io::Result<DeviceInfo> {
    let reply = transport.transact(&encode_command_frame(CMD_GET_DEVICE_INFO, &[]))?;
    parse_device_info(&reply).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "设备信息应答无法解析(回显不是 236 或帧形态不对)",
        )
    })
}

// ---------------------------------------------------------------------------
// restore 前的 diff:当前(设备)vs 目标(备份)。
// ---------------------------------------------------------------------------

const DIFF_SAMPLE_LIMIT: usize = 8;
const LED_MODE_OFFSET: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoreDiff {
    pub config_diff_bytes: usize,
    pub led_diff_bytes: usize,
    pub config_len_mismatch: Option<(usize, usize)>,
    rendered: String,
}

impl RestoreDiff {
    pub fn compare(
        current_config: &[u8],
        target_config: &[u8],
        current_led: &[u8],
        target_led: &[u8],
    ) -> Self {
        let config_len_mismatch = (current_config.len() != target_config.len())
            .then_some((current_config.len(), target_config.len()));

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

    pub fn is_noop(&self) -> bool {
        self.config_len_mismatch.is_none()
            && self.config_diff_bytes == 0
            && self.led_diff_bytes == 0
    }

    pub fn rendered(&self) -> &str {
        &self.rendered
    }
}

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
                let now_title = ProfileTitle::decode(current_config).unwrap_or_default();
                let want_title = ProfileTitle::decode(target_config).unwrap_or_default();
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

// ---------------------------------------------------------------------------
// restore 写路径
// ---------------------------------------------------------------------------

pub const RESTORE_SLOT_MAX: u8 = 7;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoreRequest {
    pub dump: DumpFile,
    pub slot: u8,
    pub yes: bool,
    pub factory: bool,
}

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

    let (cfg_acks, cfg_total) =
        write_config_blob(transport, request.slot, &request.dump.config_blob)?;
    let (led_acks, led_total) = write_led_blob(transport, request.slot, &request.dump.led_blob)?;

    out.push_str(&format!(
        "已写入槽 {}:config blob {cfg_acks}/{cfg_total} 块 ack + LED blob {led_acks}/{led_total} 块 ack(头包 0xFF 已核对,序号不作要求)。\n\
         注意:写入尚未保存到 flash——**断电/重启后本次恢复会丢失**;确认生效后\
         执行 lfd-stationctl config save --yes 保存到 flash(第二道确认)。\n",
        request.slot,
    ));
    Ok(out)
}

pub fn run_config_save(
    transport: &mut dyn CommandTransport,
    slot: u8,
    yes: bool,
) -> io::Result<String> {
    if !yes {
        return Ok(
            "尚未保存到 flash:当前写入的配置(config + LED)在**断电/重启后会丢失**。\n\
             这是二次确认(第二道,第一道是写入时的 --yes):要把当前配置固化进 flash,\
             请执行 lfd-stationctl config save --yes。\n\
             保存动作会改写 config blob 的 dataVersion(225..226),属预期行为。"
                .to_string(),
        );
    }

    let res = save_slot_to_flash(transport, slot)?;
    Ok(format!(
        "已保存到 flash(随机 id {:02x}{:02x} → 保存 id {:02x}{:02x},\
         BE 主机侧约定)。\n当前配置(config + LED)自此断电/重启后保持。",
        res.old_hi, res.old_lo, res.new_hi, res.new_lo
    ))
}
