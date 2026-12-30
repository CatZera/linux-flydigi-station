//! 配置档槽位(790B/840B config blob + 500B LED blob)的设备事务层。
//!
//! 从 `lfd-stationctl/src/config/device.rs` 下沉至此,供 CLI 与 daemon
//! 共同复用,统一修复了以下已验证缺陷:
//! - `write_config_blob` / `write_led_blob` 拒绝非 10 字节整数倍长度(原
//!   `div_ceil` 头包计数与 `chunks_exact` 静默丢尾字节不一致);
//! - `save_slot_to_flash` 前置校验 `slot <= MAX_SLOT` (`0..=7`);
//! - 槽位标题解码统一走 [`ProfileTitle::decode`]。

use std::io;
use std::time::Duration;

use lfd_station_protocol::blob::{
    CMD_READ_CONFIG_BLOB, CMD_READ_LED_BLOB, LED_BLOB_PARCELS, PARCEL_PAYLOAD_LEN,
    ParcelAssembler, encode_config_parcel, encode_config_write_start, parse_blob_parcel,
};
use lfd_station_protocol::command::{
    CMD_FLASH, CMD_MODULE_VERSIONS, FLASH_SUB_RANDOM_ID, FLASH_SUB_SAVE, MODULE_VERSIONS_SUB,
    encode_adc_calibration, encode_command_frame, encode_module_versions_query,
    parse_module_versions, parse_random_id,
};
use lfd_station_protocol::forceadapt::{AdapterConfig, AdapterMode, Side, TriggerAdapter};
use lfd_station_protocol::gamepad_config::{
    CONFIG_V30_LEN, GamepadConfig, MotionEnableType, MotionMapType, MotionUseMode, StickConfig,
    StickCurve, TriggerTravel,
};
use lfd_station_protocol::ipc::{
    ConfigListPayload, ConfigSnapshotPayload, KeyMappingPayload, MacroActionPayload, MacroPayload,
    ModuleVersionsPayload, MotionPayload, MotorPayload, ProfileSlotInfo, StickPayload,
    TriggerSidePayload, VibrationPayload,
};
use lfd_station_protocol::keymap::{KeyId, KeyTarget, TurboEnable};
use lfd_station_protocol::led::{LED_PARCEL_LEN, encode_led_parcel, encode_led_write_start};
use lfd_station_protocol::macros::{Macro, MacroAction, MacroEnable, MacroEvent};
use lfd_station_protocol::profile::{
    ACTIVE_SLOT_ECHO, MAX_SLOT, ProfileBlob, ProfileError, encode_query_active, encode_switch_slot,
    parse_active_slot,
};

use crate::blob_write::write_blob_parcels;
use crate::transport::CommandTransport;

/// 最后一个 parcel 到达后、再次排空输入队列前的等待窗口(30 ms)。
const TRAILING_PARCEL_WINDOW: Duration = Duration::from_millis(30);

/// `05 50 03` 应答里成功标志所在偏移(`r[5]==1` 成功)。
const FLASH_SAVE_STATUS_OFFSET: usize = 5;

/// 校验槽号在合法范围内(`0..=7`)。
pub fn validate_slot(slot: u8) -> io::Result<()> {
    if slot > MAX_SLOT {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            ProfileError::SlotOutOfRange { slot },
        ));
    }
    Ok(())
}

/// 读 config blob:发一条 `05 EB <cfgId>`,收齐 parcel 流并拼装。
pub fn read_config_blob(transport: &mut dyn CommandTransport, cfg_id: u8) -> io::Result<Vec<u8>> {
    read_blob_stream(transport, CMD_READ_CONFIG_BLOB, cfg_id, None)
}

/// 读 LED blob:发一条 `05 E5 <cfgId>`,收齐 50 个 parcel(500 B)。
pub fn read_led_blob(transport: &mut dyn CommandTransport, cfg_id: u8) -> io::Result<Vec<u8>> {
    read_blob_stream(transport, CMD_READ_LED_BLOB, cfg_id, Some(LED_BLOB_PARCELS))
}

fn read_blob_stream(
    transport: &mut dyn CommandTransport,
    cmd: u8,
    cfg_id: u8,
    fixed_expected: Option<usize>,
) -> io::Result<Vec<u8>> {
    let first = transport.transact(&encode_command_frame(cmd, &[cfg_id]))?;
    let first = parse_blob_parcel(&first, cmd).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("命令 {cmd:#04x} 的应答不是 parcel 形态(回显或帧长不对)"),
        )
    })?;

    let mut asm = ParcelAssembler::new();
    asm.add(first).map_err(parcel_conflict_error)?;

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

    std::thread::sleep(TRAILING_PARCEL_WINDOW);
    transport.drain_pending();

    Ok(blob)
}

fn add_reply(asm: &mut ParcelAssembler, reply: &[u8], cmd: u8) -> io::Result<()> {
    let parcel = parse_blob_parcel(reply, cmd).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("命令 {cmd:#04x} 的应答不是 parcel 形态(回显或帧长不对)"),
        )
    })?;
    asm.add(parcel).map_err(parcel_conflict_error)
}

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

fn parcel_conflict_error(conflict: lfd_station_protocol::blob::ParcelConflict) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, conflict.to_string())
}

/// 校验 blob 长度必须是 `parcel_len` (10) 的非零整数倍且 parcel 数 ≤ 255。
fn validate_blob_len(label: &str, blob: &[u8], parcel_len: usize) -> io::Result<u8> {
    if blob.is_empty() || !blob.len().is_multiple_of(parcel_len) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "{label}长度非法:{} 字节(必须是 {parcel_len} 字节的非零整数倍)",
                blob.len()
            ),
        ));
    }
    let count = blob.len() / parcel_len;
    u8::try_from(count).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{label}分包数 {count} 超过单字节上限 255"),
        )
    })
}

/// 整写 config blob:`05 EA <N> A0 <cfgId>` + N × `05 22 <10 B> A0 <idx>`。
pub fn write_config_blob(
    transport: &mut dyn CommandTransport,
    cfg_id: u8,
    blob: &[u8],
) -> io::Result<(usize, usize)> {
    let total = validate_blob_len("config blob ", blob, PARCEL_PAYLOAD_LEN)?;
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
        encode_config_write_start(total, cfg_id),
        parcels,
    )
}

/// 整写 LED blob:`05 E7 <cfgId> <N>` + N × `05 33 <10 B> A0 <idx>`。
pub fn write_led_blob(
    transport: &mut dyn CommandTransport,
    cfg_id: u8,
    blob: &[u8],
) -> io::Result<(usize, usize)> {
    let total = validate_blob_len("LED blob ", blob, LED_PARCEL_LEN)?;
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
        encode_led_write_start(cfg_id, total),
        parcels,
    )
}

/// flash 保存结果(随机 id → 保存 id)。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FlashSaveResult {
    pub old_hi: u8,
    pub old_lo: u8,
    pub new_hi: u8,
    pub new_lo: u8,
}

/// 将指定槽位配置固化到 flash(`05 50 02 <slot>` → `05 50 03 <hi> <lo>`)。
pub fn save_slot_to_flash(
    transport: &mut dyn CommandTransport,
    slot: u8,
) -> io::Result<FlashSaveResult> {
    validate_slot(slot)?;

    let reply = transport.transact_payload_echo(
        &encode_command_frame(CMD_FLASH, &[FLASH_SUB_RANDOM_ID, slot]),
        &[CMD_FLASH, FLASH_SUB_RANDOM_ID],
    )?;
    let (old_hi, old_lo) = parse_random_id(&reply).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "随机 id 应答无法解析(payload 回显不是 50 02 或帧形态不对)",
        )
    })?;

    let id = u16::from_be_bytes([old_hi, old_lo]).wrapping_add(1);
    let [new_hi, new_lo] = id.to_be_bytes();

    let reply = transport.transact_payload_echo(
        &encode_command_frame(CMD_FLASH, &[FLASH_SUB_SAVE, new_hi, new_lo]),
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

    Ok(FlashSaveResult {
        old_hi,
        old_lo,
        new_hi,
        new_lo,
    })
}

/// 切换当前激活槽位:先 `read_config_blob` 将固件当前槽游标定位回 `slot`
/// 并确认设备在线可达,再 fire-and-forget 发送 `05 50 05 <slot>`(DInput 下无回包)。
pub fn switch_active_slot(transport: &mut dyn CommandTransport, slot: u8) -> io::Result<()> {
    let frame = encode_switch_slot(slot)
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidInput, err))?;
    let _ = read_config_blob(transport, slot)?;
    transport.send(&frame)?;
    Ok(())
}

/// 查询当前激活槽位(`05 EB A0`,payload 回显 `AA AC`);设备静默或形状不符降级为 `None`。
pub fn query_active_slot(transport: &mut dyn CommandTransport) -> io::Result<Option<u8>> {
    let reply = match transport.transact_payload_echo(&encode_query_active(), &ACTIVE_SLOT_ECHO) {
        Ok(reply) => reply,
        Err(err) if err.kind() == io::ErrorKind::TimedOut => return Ok(None),
        Err(err) => return Err(err),
    };
    Ok(parse_active_slot(&reply).filter(|&slot| slot <= MAX_SLOT))
}

/// 枚举 8 个配置档槽位:先查激活槽,再逐槽只读 config blob(不碰 LED),
/// 最后若已知激活槽则定位游标并重发 `05 50 05` 恢复激活槽。
pub fn list_profile_slots(transport: &mut dyn CommandTransport) -> io::Result<ConfigListPayload> {
    let active_slot = query_active_slot(transport)?;

    let mut slots = Vec::with_capacity(usize::from(MAX_SLOT) + 1);
    for slot in 0..=MAX_SLOT {
        let blob = read_config_blob(transport, slot)?;
        let title = ProfileBlob::parse(&blob)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?
            .read_title();
        slots.push(ProfileSlotInfo {
            slot,
            kind: if slot <= 3 {
                "gamepad".to_string()
            } else {
                "switch".to_string()
            },
            title,
            active: Some(slot) == active_slot,
        });
    }

    let (restored_active_slot, note) = match active_slot {
        Some(slot) => match switch_active_slot(transport, slot) {
            Ok(()) => (
                true,
                format!(
                    "读序说明:激活槽查询(05 EB A0)在最前;逐槽只读 config 不读 LED;已定位游标并重发 05 50 05 恢复激活槽 {slot}。"
                ),
            ),
            Err(err) => (
                false,
                format!(
                    "读序说明:恢复激活槽 {slot} 失败({err}),设备游标可能停在槽 {MAX_SLOT}。"
                ),
            ),
        },
        None => (
            false,
            format!(
                "当前激活槽未知(05 EB A0 无有效应答或超时);逐槽读取后设备游标可能停在槽 {MAX_SLOT}。"
            ),
        ),
    };

    Ok(ConfigListPayload {
        active_slot,
        restored_active_slot,
        slots,
        note,
    })
}

/// 统一 config 槽位编辑结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlotEditResult {
    pub cfg_acks: usize,
    pub cfg_total: usize,
    pub led_acks: usize,
    pub led_total: usize,
}

/// 统一 config 槽位编辑事务:校验槽号 → 读 config & LED → 调用 `edit` 变换
/// config blob → 写回 config & 原样回写 LED(保持 config→LED 顺序)。
pub fn edit_config_slot<F>(
    transport: &mut dyn CommandTransport,
    slot: u8,
    edit: F,
) -> io::Result<SlotEditResult>
where
    F: FnOnce(&[u8]) -> io::Result<Vec<u8>>,
{
    validate_slot(slot)?;
    let current_config = read_config_blob(transport, slot)?;
    let current_led = read_led_blob(transport, slot)?;
    let target_config = edit(&current_config)?;
    let (cfg_acks, cfg_total) = write_config_blob(transport, slot, &target_config)?;
    let (led_acks, led_total) = write_led_blob(transport, slot, &current_led)?;
    Ok(SlotEditResult {
        cfg_acks,
        cfg_total,
        led_acks,
        led_total,
    })
}

/// 将指定槽位重置为出厂默认布局(保留标题,重置键表/连发/摇杆/扳机行程/ForceAdapt/体感/震动/宏区)。
/// 写入只进 RAM,需配合 `save_slot_to_flash` 固化到 flash。
pub fn reset_slot_to_factory(
    transport: &mut dyn CommandTransport,
    slot: u8,
) -> io::Result<SlotEditResult> {
    edit_config_slot(transport, slot, |blob| {
        let mut cfg = GamepadConfig::parse(blob)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
        cfg.reset_to_factory();
        Ok(cfg.encode())
    })
}

/// 读取指定槽位完整配置快照(只读 config blob,不读 LED)。
pub fn read_config_snapshot(
    transport: &mut dyn CommandTransport,
    slot: u8,
) -> io::Result<ConfigSnapshotPayload> {
    validate_slot(slot)?;
    let blob = read_config_blob(transport, slot)?;
    let cfg = GamepadConfig::parse(&blob)
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;

    let proto_version = format!("{}.{}", cfg.proto_version >> 8, cfg.proto_version & 0xff);

    let mut keys = Vec::with_capacity(32);
    for idx in 0..=KeyId::MAX_INDEX {
        let key_id = KeyId::from_index(idx).expect("0..=31 必合法");
        let row = cfg.keys.row(key_id);
        let (mode, target) = match row.target {
            KeyTarget::Identity => ("identity".to_string(), key_id.name().to_string()),
            KeyTarget::Remap(to) => ("remap".to_string(), to.name().to_string()),
            KeyTarget::Macro => ("macro".to_string(), "macro".to_string()),
            KeyTarget::KeyboardMouse => ("kbm".to_string(), "kbm".to_string()),
        };
        let turbo_enable = match row.turbo_enable {
            TurboEnable::Close => None,
            TurboEnable::Press => Some("press".to_string()),
            TurboEnable::Click => Some("click".to_string()),
        };
        let turbo_freq = if row.turbo_enable != TurboEnable::Close || row.turbo_freq > 0 {
            Some(row.turbo_freq)
        } else {
            None
        };
        keys.push(KeyMappingPayload {
            key: key_id.name().to_string(),
            key_id: idx,
            mode,
            target,
            turbo_enable,
            turbo_freq,
        });
    }

    let macros = cfg
        .macros
        .macros()
        .into_iter()
        .map(|m| {
            let mut prev_t = 0u32;
            let total_ms = m.actions.last().map_or(0, |a| a.t_ms);
            let actions = m
                .actions
                .into_iter()
                .map(|a| {
                    let delay_ms = a.t_ms.saturating_sub(prev_t);
                    prev_t = a.t_ms;
                    MacroActionPayload {
                        delay_ms,
                        key: a.key.name().to_string(),
                        event: a.event.name().to_string(),
                    }
                })
                .collect();
            MacroPayload {
                bind_key: m.key.name().to_string(),
                enable: m.enable.name().to_string(),
                total_ms,
                actions,
            }
        })
        .collect();

    Ok(ConfigSnapshotPayload {
        slot,
        proto_version,
        data_version: cfg.data_version,
        title: cfg.title,
        keys,
        left_stick: stick_payload(cfg.left_stick),
        right_stick: stick_payload(cfg.right_stick),
        left_trigger: trigger_side_payload(cfg.left_trigger, cfg.left_forceadapt),
        right_trigger: trigger_side_payload(cfg.right_trigger, cfg.right_forceadapt),
        motion: MotionPayload {
            map_type: cfg.motion.map_type.name().to_string(),
            enable_key1: cfg.motion.enable_key1,
            enable_key2: cfg.motion.enable_key2,
            enable_type: cfg.motion.enable_type.name().to_string(),
            dead_zone: cfg.motion.dead_zone,
            sensitivity: cfg.motion.sensitivity,
            use_mode: cfg.motion.use_mode.name().to_string(),
        },
        vibration: VibrationPayload {
            enabled: cfg.vibration.enabled,
            left: MotorPayload {
                enabled: cfg.vibration.left.enabled,
                min: cfg.vibration.left.min,
                max: cfg.vibration.left.max,
                scale: cfg.vibration.left.scale,
            },
            right: MotorPayload {
                enabled: cfg.vibration.right.enabled,
                min: cfg.vibration.right.min,
                max: cfg.vibration.right.max,
                scale: cfg.vibration.right.scale,
            },
        },
        macros,
    })
}

fn stick_payload(stick: StickConfig) -> StickPayload {
    StickPayload {
        curve: stick.curve.name().to_string(),
        dead_zone: stick.dead_zone,
        p1x: stick.p1x,
        p1y: stick.p1y,
        p2x: stick.p2x,
        p2y: stick.p2y,
        end: stick.end,
    }
}

fn trigger_side_payload(travel: TriggerTravel, adapter: TriggerAdapter) -> TriggerSidePayload {
    let p = adapter.params();
    let bind = adapter.bind();
    let mut payload = TriggerSidePayload {
        zero: travel.zero,
        end: travel.end,
        mode: match adapter.mode() {
            Ok(AdapterMode::Normal) => "normal".to_string(),
            Ok(AdapterMode::Racing) => "racing".to_string(),
            Ok(AdapterMode::Recoil) => "recoil".to_string(),
            Ok(AdapterMode::Sniper) => "sniper".to_string(),
            Ok(AdapterMode::Lock) => "lock".to_string(),
            Ok(AdapterMode::Vibration) => "vibration".to_string(),
            Err(b) => format!("unknown({b:#04x})"),
        },
        mode_type: adapter.bytes()[0],
        raw_params: p.to_vec(),
        start: None,
        damping: None,
        start_force: None,
        strength: None,
        freq: None,
        stroke: None,
        resistance: None,
        pos: None,
        scale: None,
        block: None,
        out: None,
    };
    match adapter.mode() {
        Ok(AdapterMode::Normal) | Err(_) => {}
        Ok(AdapterMode::Racing) => {
            payload.start = Some(p[0]);
            payload.damping = Some(p[1]);
            payload.out = Some(p[2] != 0);
        }
        Ok(AdapterMode::Recoil) => {
            payload.start = Some(p[0]);
            payload.start_force = Some(p[1]);
            payload.strength = Some(p[2]);
            payload.freq = Some(p[3]);
            payload.out = Some(p[4] != 0);
        }
        Ok(AdapterMode::Sniper) => {
            payload.start = Some(p[0]);
            payload.stroke = Some(p[1]);
            payload.resistance = Some(p[2]);
            payload.out = Some(p[4] != 0);
        }
        Ok(AdapterMode::Lock) => {
            payload.pos = Some(p[0]);
        }
        Ok(AdapterMode::Vibration) => {
            payload.block = Some(bind.filter);
            payload.scale = Some(bind.scale);
            payload.stroke = Some(p[0]);
            payload.freq = Some(p[1]);
        }
    }
    payload
}

/// 修改单个按键映射与可选连发设置(写 RAM blob)。
pub fn set_keymap_entry(
    transport: &mut dyn CommandTransport,
    slot: u8,
    key: &str,
    target: &str,
    turbo_enable: Option<&str>,
    turbo_freq: Option<u8>,
) -> io::Result<String> {
    let key_id = KeyId::from_name(key).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("未知按键名 {key:?}"),
        )
    })?;
    let parsed_target = match target {
        "identity" => KeyTarget::Identity,
        "macro" => KeyTarget::Macro,
        "km" | "kbm" | "keyboard_mouse" => KeyTarget::KeyboardMouse,
        other => {
            let to = KeyId::from_name(other).ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("未知目标映射 {other:?}(可用 identity/macro/kbm 或物理键名)"),
                )
            })?;
            if to == key_id {
                KeyTarget::Identity
            } else {
                KeyTarget::Remap(to)
            }
        }
    };
    let parsed_turbo = match turbo_enable {
        None => None,
        Some("close" | "off" | "none") => Some(TurboEnable::Close),
        Some("press") => Some(TurboEnable::Press),
        Some("click") => Some(TurboEnable::Click),
        Some(other) => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("未知 turbo_enable {other:?}(只认 close/press/click)"),
            ));
        }
    };

    let res = edit_config_slot(transport, slot, |blob| {
        let mut cfg = GamepadConfig::parse(blob)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
        cfg.keys.set_target(key_id, parsed_target);
        if parsed_turbo.is_some() || turbo_freq.is_some() {
            let current = cfg.keys.row(key_id);
            let enable = parsed_turbo.unwrap_or(current.turbo_enable);
            let freq = turbo_freq.unwrap_or(current.turbo_freq);
            cfg.keys.set_turbo(key_id, enable, freq);
        }
        Ok(cfg.encode())
    })?;

    Ok(format!(
        "已更新槽 {slot} 按键 {key} → {target}(config {}/{} ack, LED {}/{} ack;尚未保存到 flash)",
        res.cfg_acks, res.cfg_total, res.led_acks, res.led_total
    ))
}

/// ForceAdapt 设置参数集合。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ForceAdaptParams {
    pub start: Option<u8>,
    pub damping: Option<u8>,
    pub start_force: Option<u8>,
    pub strength: Option<u8>,
    pub freq: Option<u8>,
    pub stroke: Option<u8>,
    pub resistance: Option<u8>,
    pub pos: Option<u8>,
    pub scale: Option<u8>,
    pub block: Option<u8>,
    pub out: Option<bool>,
}

/// 设置指定侧 ForceAdapt 模式与可选行程 zero/end(写 RAM blob)。
pub fn set_forceadapt(
    transport: &mut dyn CommandTransport,
    slot: u8,
    side: &str,
    mode: &str,
    params: &ForceAdaptParams,
    zero: Option<u8>,
    end: Option<u8>,
) -> io::Result<String> {
    let parsed_side = match side {
        "L" | "l" | "left" => Side::Left,
        "R" | "r" | "right" => Side::Right,
        other => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("侧必须是 L 或 R(或 left/right),实际 {other:?}"),
            ));
        }
    };
    let req = |name: &str, val: Option<u8>| -> io::Result<u8> {
        val.ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("ForceAdapt 模式 {mode} 需要参数 {name}"),
            )
        })
    };
    let adapter_cfg = match mode {
        "normal" => AdapterConfig::Normal,
        "racing" => AdapterConfig::Racing {
            start: req("start", params.start)?,
            damping: req("damping", params.damping)?,
        },
        "recoil" => AdapterConfig::Recoil {
            start: req("start", params.start)?,
            start_force: req("start_force", params.start_force)?,
            strength: req("strength", params.strength)?,
            freq: req("freq", params.freq)?,
            out: params.out.unwrap_or(false),
        },
        "sniper" => AdapterConfig::Sniper {
            start: req("start", params.start)?,
            stroke: req("stroke", params.stroke)?,
            resistance: req("resistance", params.resistance)?,
            out: params.out.unwrap_or(false),
        },
        "lock" => AdapterConfig::Lock {
            pos: req("pos", params.pos)?,
        },
        "vibration" => AdapterConfig::Vibration {
            block: req("block", params.block)?,
            scale: req("scale", params.scale)?,
            stroke: req("stroke", params.stroke)?,
            freq: req("freq", params.freq)?,
        },
        other => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("未知 ForceAdapt 模式 {other:?}(可选 normal/racing/recoil/sniper/lock/vibration)"),
            ));
        }
    };
    let block = adapter_cfg
        .to_block()
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidInput, err))?;

    let res = edit_config_slot(transport, slot, |blob| {
        let mut cfg = GamepadConfig::parse(blob)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
        match parsed_side {
            Side::Left => {
                cfg.left_forceadapt = block;
                if let Some(z) = zero {
                    cfg.left_trigger.zero = z;
                }
                if let Some(e) = end {
                    cfg.left_trigger.end = e;
                }
            }
            Side::Right => {
                cfg.right_forceadapt = block;
                if let Some(z) = zero {
                    cfg.right_trigger.zero = z;
                }
                if let Some(e) = end {
                    cfg.right_trigger.end = e;
                }
            }
        }
        Ok(cfg.encode())
    })?;

    Ok(format!(
        "已更新槽 {slot} {} 扳机 → {}(config {}/{} ack, LED {}/{} ack;尚未保存到 flash)",
        match parsed_side {
            Side::Left => "左",
            Side::Right => "右",
        },
        adapter_cfg.describe(),
        res.cfg_acks,
        res.cfg_total,
        res.led_acks,
        res.led_total
    ))
}

/// 写入或更新绑定键上的宏;若 `bind_keymap == Some(true)` 同步把键表该键设为 `KeyTarget::Macro`。
pub fn upsert_macro(
    transport: &mut dyn CommandTransport,
    slot: u8,
    bind_key: &str,
    enable: &str,
    actions: &[MacroActionPayload],
    bind_keymap: Option<bool>,
) -> io::Result<String> {
    let key_id = KeyId::from_name(bind_key).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("未知绑定键 {bind_key:?}"),
        )
    })?;
    let enable_mode = MacroEnable::from_name(enable).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("未知宏使能模式 {enable:?}(可选 none/once/press/click)"),
        )
    })?;
    if actions.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "宏至少需要一步动作(actions 不能为空)",
        ));
    }

    let mut t_ms = 0u32;
    let mut parsed_actions = Vec::with_capacity(actions.len());
    for (idx, a) in actions.iter().enumerate() {
        t_ms = t_ms.checked_add(a.delay_ms).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("第 {idx} 步动作累计时间溢出"),
            )
        })?;
        let action_key = KeyId::from_name(&a.key).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("第 {idx} 步动作键名 {:?} 未知", a.key),
            )
        })?;
        let event = MacroEvent::from_name(&a.event).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("第 {idx} 步动作事件 {:?} 未知(只认 press/release)", a.event),
            )
        })?;
        parsed_actions.push(MacroAction {
            t_ms,
            key: action_key,
            event,
        });
    }

    let macro_item = Macro {
        key: key_id,
        enable: enable_mode,
        actions: parsed_actions,
    };

    let res = edit_config_slot(transport, slot, |blob| {
        let mut cfg = GamepadConfig::parse(blob)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
        cfg.macros
            .set_macro(macro_item)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidInput, err))?;
        if bind_keymap == Some(true) {
            cfg.keys.set_target(key_id, KeyTarget::Macro);
        }
        Ok(cfg.encode())
    })?;

    Ok(format!(
        "已写入槽 {slot} 键 {bind_key} 上的宏({} 步, config {}/{} ack, LED {}/{} ack;尚未保存到 flash)",
        actions.len(),
        res.cfg_acks,
        res.cfg_total,
        res.led_acks,
        res.led_total
    ))
}

/// 删除绑定键上的宏(写 RAM blob)。
pub fn delete_macro(
    transport: &mut dyn CommandTransport,
    slot: u8,
    bind_key: &str,
) -> io::Result<String> {
    let key_id = KeyId::from_name(bind_key).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("未知绑定键 {bind_key:?}"),
        )
    })?;

    let res = edit_config_slot(transport, slot, |blob| {
        let mut cfg = GamepadConfig::parse(blob)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
        let existing = cfg.macros.macros();
        let remaining: Vec<Macro> = existing.into_iter().filter(|m| m.key != key_id).collect();
        if remaining.len() == cfg.macros.macros().len() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("槽 {slot} 键 {bind_key} 上没有绑定宏"),
            ));
        }
        cfg.macros
            .set_macros(&remaining)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidInput, err))?;
        Ok(cfg.encode())
    })?;

    Ok(format!(
        "已删除槽 {slot} 键 {bind_key} 上的宏(config {}/{} ack, LED {}/{} ack;尚未保存到 flash)",
        res.cfg_acks, res.cfg_total, res.led_acks, res.led_total
    ))
}

/// 导出指定槽位原始 `.fdgprofile` config blob 字节(只读 config blob)。
pub fn export_fdgprofile_bytes(
    transport: &mut dyn CommandTransport,
    slot: u8,
) -> io::Result<Vec<u8>> {
    validate_slot(slot)?;
    read_config_blob(transport, slot)
}

/// 导入 `.fdgprofile` config blob 字节到指定槽位(校验 v3.0 790B/`00 03` 或 v3.1 840B/`01 03`,
/// 读取并原样回写现有 LED blob,避免槽位灯效被破坏)。
pub fn import_fdgprofile_bytes(
    transport: &mut dyn CommandTransport,
    slot: u8,
    fdg_bytes: &[u8],
) -> io::Result<String> {
    validate_slot(slot)?;
    let layout_label = match (
        fdg_bytes.len(),
        fdg_bytes.first().copied(),
        fdg_bytes.get(1).copied(),
    ) {
        (CONFIG_V30_LEN, Some(0x00), Some(0x03)) => "v3.0",
        (840, Some(0x01), Some(0x03)) => "v3.1",
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "无效的 .fdgprofile:长度 {} 字节、头 {:02x?}(期望 790B 配 00 03 或 840B 配 01 03)",
                    fdg_bytes.len(),
                    &fdg_bytes[..fdg_bytes.len().min(2)]
                ),
            ));
        }
    };

    let current_led = read_led_blob(transport, slot)?;
    let (cfg_acks, cfg_total) = write_config_blob(transport, slot, fdg_bytes)?;
    let (led_acks, led_total) = write_led_blob(transport, slot, &current_led)?;

    Ok(format!(
        "已导入 {layout_label}({} B)到槽 {slot}(config {cfg_acks}/{cfg_total} ack, LED {led_acks}/{led_total} ack;尚未保存到 flash)",
        fdg_bytes.len()
    ))
}

/// 字节数组编码为小写十六进制字符串。
pub fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

/// 设置指定侧摇杆曲线与死区/边缘参数(写 RAM blob)。
#[allow(clippy::too_many_arguments)]
pub fn set_stick_config(
    transport: &mut dyn CommandTransport,
    slot: u8,
    side: &str,
    curve: &str,
    dead_zone: u8,
    edge: u8,
    p1x: u8,
    p1y: u8,
    p2x: u8,
    p2y: u8,
) -> io::Result<String> {
    let is_left = match side {
        "L" | "l" | "left" => true,
        "R" | "r" | "right" => false,
        other => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("未知摇杆侧 {other:?}(可选 left/right/L/R)"),
            ));
        }
    };
    let parsed_curve = StickCurve::from_name(curve).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("未知摇杆曲线 {curve:?}"),
        )
    })?;
    for (name, val) in [
        ("dead_zone", dead_zone),
        ("edge", edge),
        ("p1x", p1x),
        ("p1y", p1y),
        ("p2x", p2x),
        ("p2y", p2y),
    ] {
        if val > 127 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("摇杆参数 {name} 超出范围 0..=127: {val}"),
            ));
        }
    }

    let res = edit_config_slot(transport, slot, |blob| {
        let mut cfg = GamepadConfig::parse(blob)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
        let s = if is_left {
            &mut cfg.left_stick
        } else {
            &mut cfg.right_stick
        };
        if parsed_curve != StickCurve::Custom {
            s.apply_curve_preset(parsed_curve);
            s.dead_zone = dead_zone;
            s.end = edge;
        } else {
            s.curve = StickCurve::Custom;
            s.dead_zone = dead_zone;
            s.p1x = p1x;
            s.p1y = p1y;
            s.p2x = p2x;
            s.p2y = p2y;
            s.end = edge;
        }
        Ok(cfg.encode())
    })?;

    let side_label = if is_left { "左" } else { "右" };
    Ok(format!(
        "已设置槽 {slot} {side_label}摇杆(曲线 {curve}, 死区 {dead_zone}, 边缘 {edge}; config {}/{} ack, LED {}/{} ack;尚未保存到 flash)",
        res.cfg_acks, res.cfg_total, res.led_acks, res.led_total
    ))
}

/// 设置体感映射参数(写 RAM blob)。
#[allow(clippy::too_many_arguments)]
pub fn set_motion_config(
    transport: &mut dyn CommandTransport,
    slot: u8,
    map_type: &str,
    enable_key1: u8,
    enable_key2: u8,
    enable_type: &str,
    dead_zone: u8,
    sensitivity: u8,
    use_mode: &str,
) -> io::Result<String> {
    let parsed_map = MotionMapType::from_name(map_type).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("未知体感映射类型 {map_type:?}"),
        )
    })?;
    let parsed_enable = MotionEnableType::from_name(enable_type).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("未知体感启用方式 {enable_type:?}"),
        )
    })?;
    let parsed_use_mode = MotionUseMode::from_name(use_mode).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("未知体感使用模式 {use_mode:?}"),
        )
    })?;

    let res = edit_config_slot(transport, slot, |blob| {
        let mut cfg = GamepadConfig::parse(blob)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
        cfg.motion.map_type = parsed_map;
        cfg.motion.enable_key1 = enable_key1;
        cfg.motion.enable_key2 = enable_key2;
        cfg.motion.enable_type = parsed_enable;
        cfg.motion.dead_zone = dead_zone;
        cfg.motion.sensitivity = sensitivity;
        cfg.motion.use_mode = parsed_use_mode;
        Ok(cfg.encode())
    })?;

    Ok(format!(
        "已设置槽 {slot} 体感映射(类型 {map_type}, 灵敏度 {sensitivity}, 死区 {dead_zone}; config {}/{} ack, LED {}/{} ack;尚未保存到 flash)",
        res.cfg_acks, res.cfg_total, res.led_acks, res.led_total
    ))
}

/// 设置握把马达震动强度与开关(写 RAM blob)。
pub fn set_grip_vibration(
    transport: &mut dyn CommandTransport,
    slot: u8,
    enabled: bool,
    left_scale: u8,
    right_scale: u8,
    left_enabled: Option<bool>,
    right_enabled: Option<bool>,
) -> io::Result<String> {
    if left_scale > 100 || right_scale > 100 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("握把震动强度超出范围 0..=100: left={left_scale}, right={right_scale}"),
        ));
    }

    let res = edit_config_slot(transport, slot, |blob| {
        let mut cfg = GamepadConfig::parse(blob)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
        cfg.vibration.enabled = enabled;
        cfg.vibration.left.scale = left_scale;
        cfg.vibration.right.scale = right_scale;
        if let Some(b) = left_enabled {
            cfg.vibration.left.enabled = b;
        }
        if let Some(b) = right_enabled {
            cfg.vibration.right.enabled = b;
        }
        Ok(cfg.encode())
    })?;

    Ok(format!(
        "已设置槽 {slot} 握把震动(总开关 {enabled}, 左 {left_scale}%, 右 {right_scale}%; config {}/{} ack, LED {}/{} ack;尚未保存到 flash)",
        res.cfg_acks, res.cfg_total, res.led_acks, res.led_total
    ))
}

/// 开启或关闭 ADC 校准窗口(`05 E2 01` / `05 E2 02`,fire-and-forget)。
pub fn set_adc_calibration(transport: &mut dyn CommandTransport, open: bool) -> io::Result<String> {
    transport.send(&encode_adc_calibration(open))?;
    if open {
        Ok("已开启 ADC 校准窗口(05 E2 01):手柄 LCD 将显示 Calibrating 且暂停摇杆/扳机上报，请按提示完成摇杆转圈与扳机按到底后关闭校准窗口".to_string())
    } else {
        Ok("已关闭 ADC 校准窗口(05 E2 02):手柄恢复正常上报".to_string())
    }
}

/// 查询子模组版本(`05 F5 01`)。
pub fn query_module_versions(
    transport: &mut dyn CommandTransport,
) -> io::Result<ModuleVersionsPayload> {
    let reply = transport.transact_payload_echo(
        &encode_module_versions_query(),
        &[CMD_MODULE_VERSIONS, MODULE_VERSIONS_SUB],
    )?;
    let mv = parse_module_versions(&reply).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "05 F5 01 模组版本应答解析失败(帧形态或回显不符)",
        )
    })?;
    Ok(ModuleVersionsPayload {
        trigger: mv.trigger,
        screen: mv.screen,
        switch: mv.switch,
        adc: mv.adc,
        nearlink: mv.nearlink,
        raw_hex: encode_hex(&mv.raw),
    })
}
