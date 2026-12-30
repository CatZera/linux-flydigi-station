//! 790B v3.0 config blob 的统一领域模型与 diff-only 字节精确编解码。
//!
//! 整合既有 [`crate::keymap`]、[`crate::forceadapt`]、[`crate::macros`]、
//! [`crate::profile`] 并补齐摇杆曲线、扳机行程、体感映射与握把震动字段;
//! 保留原始 `raw` 字节,序列化时只对相对 `raw` 发生变更的字段组打补丁,
//! 确保未建模字节与等价固件编码逐字节无损往返。

use std::fmt;

use crate::blob::CONFIG_DATA_VERSION_OFFSET;
use crate::forceadapt::{AdapterConfig, Side, TriggerAdapter};
use crate::keymap::{KEY_TABLE_END, KEY_TABLE_OFFSET, KeyId, KeyTable, KeyTableError, KeyTarget, TurboEnable};
use crate::macros::{MACRO_REGION_END, MACRO_REGION_OFFSET, MacroTable, MacroTableError};
use crate::profile::{ProfileError, ProfileTitle, TITLE_END, TITLE_OFFSET};

/// v3.0 config blob 标准长度(790 字节)。
pub const CONFIG_V30_LEN: usize = 790;

/// 左摇杆配置偏移(7 字节:109..116)。
pub const LEFT_STICK_OFFSET: usize = 109;
/// 右摇杆配置偏移(7 字节:116..123)。
pub const RIGHT_STICK_OFFSET: usize = 116;
/// 摇杆配置长度。
pub const STICK_LEN: usize = 7;

/// 左扳机行程配置偏移(7 字节:123..130)。
pub const LEFT_TRIGGER_OFFSET: usize = 123;
/// 右扳机行程配置偏移(7 字节:130..137)。
pub const RIGHT_TRIGGER_OFFSET: usize = 130;
/// 扳机行程配置长度。
pub const TRIGGER_TRAVEL_LEN: usize = 7;

/// 体感映射配置偏移(8 字节:137..145)。
pub const MOTION_OFFSET: usize = 137;
/// 体感映射配置长度。
pub const MOTION_LEN: usize = 8;

/// 握把震动配置偏移(9 字节:145..154)。
pub const VIBRATION_OFFSET: usize = 145;
/// 握把震动配置长度。
pub const VIBRATION_LEN: usize = 9;

/// 摇杆响应曲线预设。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StickCurve {
    Default = 0,
    Quick = 1,
    Slow = 2,
    Custom = 3,
}

impl StickCurve {
    pub const fn as_byte(self) -> u8 {
        self as u8
    }

    pub const fn from_byte(value: u8) -> Option<Self> {
        match value {
            0 => Some(Self::Default),
            1 => Some(Self::Quick),
            2 => Some(Self::Slow),
            3 => Some(Self::Custom),
            _ => None,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Quick => "quick",
            Self::Slow => "slow",
            Self::Custom => "custom",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "default" => Some(Self::Default),
            "quick" => Some(Self::Quick),
            "slow" => Some(Self::Slow),
            "custom" => Some(Self::Custom),
            _ => None,
        }
    }
}

/// 单侧摇杆配置(7 字节)。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StickConfig {
    pub curve: StickCurve,
    pub dead_zone: u8,
    pub p1x: u8,
    pub p1y: u8,
    pub p2x: u8,
    pub p2y: u8,
    pub end: u8,
}

impl StickConfig {
    /// 出厂默认摇杆配置(`Default` 曲线)。
    pub fn factory_default() -> Self {
        let mut s = Self {
            curve: StickCurve::Default,
            dead_zone: 0,
            p1x: 15,
            p1y: 23,
            p2x: 127,
            p2y: 127,
            end: 127,
        };
        s.apply_curve_preset(StickCurve::Default);
        s
    }

    /// 应用曲线预设(`Custom` 保留现有控制点与死区/终点)。
    pub fn apply_curve_preset(&mut self, curve: StickCurve) {
        self.curve = curve;
        match curve {
            StickCurve::Default => {
                self.dead_zone = 0;
                self.p1x = 15;
                self.p1y = 23;
                self.p2x = 127;
                self.p2y = 127;
                self.end = 127;
            }
            StickCurve::Quick => {
                self.dead_zone = 0;
                self.p1x = 64;
                self.p1y = 96;
                self.p2x = 127;
                self.p2y = 127;
                self.end = 127;
            }
            StickCurve::Slow => {
                self.dead_zone = 0;
                self.p1x = 64;
                self.p1y = 32;
                self.p2x = 127;
                self.p2y = 127;
                self.end = 127;
            }
            StickCurve::Custom => {}
        }
    }

    fn parse(bytes: &[u8], side: &'static str) -> Result<Self, GamepadConfigError> {
        let curve = StickCurve::from_byte(bytes[0]).ok_or(GamepadConfigError::InvalidEnum {
            field: side,
            value: bytes[0],
        })?;
        Ok(Self {
            curve,
            dead_zone: bytes[1],
            p1x: bytes[2],
            p1y: bytes[3],
            p2x: bytes[4],
            p2y: bytes[5],
            end: bytes[6],
        })
    }

    fn to_bytes(self) -> [u8; STICK_LEN] {
        [
            self.curve.as_byte(),
            self.dead_zone,
            self.p1x,
            self.p1y,
            self.p2x,
            self.p2y,
            self.end,
        ]
    }
}

/// 单侧扳机行程配置(7 字节)。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TriggerTravel {
    pub kind: u8,
    pub zero: u8,
    pub p1x: u8,
    pub p1y: u8,
    pub p2x: u8,
    pub p2y: u8,
    pub end: u8,
}

impl TriggerTravel {
    /// 出厂默认行程。
    pub const fn factory_default() -> Self {
        Self {
            kind: 0,
            zero: 0,
            p1x: 0,
            p1y: 0,
            p2x: 255,
            p2y: 255,
            end: 255,
        }
    }

    fn parse(bytes: &[u8]) -> Self {
        Self {
            kind: bytes[0],
            zero: bytes[1],
            p1x: bytes[2],
            p1y: bytes[3],
            p2x: bytes[4],
            p2y: bytes[5],
            end: bytes[6],
        }
    }

    fn to_bytes(self) -> [u8; TRIGGER_TRAVEL_LEN] {
        [
            self.kind, self.zero, self.p1x, self.p1y, self.p2x, self.p2y, self.end,
        ]
    }
}

/// 体感映射目标。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MotionMapType {
    Off = 0,
    LeftStick = 1,
    RightStick = 2,
    Mouse = 3,
}

impl MotionMapType {
    pub const fn as_byte(self) -> u8 {
        self as u8
    }

    pub const fn from_byte(value: u8) -> Option<Self> {
        match value {
            0 => Some(Self::Off),
            1 => Some(Self::LeftStick),
            2 => Some(Self::RightStick),
            3 => Some(Self::Mouse),
            _ => None,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::LeftStick => "left_stick",
            Self::RightStick => "right_stick",
            Self::Mouse => "mouse",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "off" => Some(Self::Off),
            "left_stick" => Some(Self::LeftStick),
            "right_stick" => Some(Self::RightStick),
            "mouse" => Some(Self::Mouse),
            _ => None,
        }
    }
}

/// 体感激活方式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MotionEnableType {
    Click = 0,
    Press = 1,
}

impl MotionEnableType {
    pub const fn as_byte(self) -> u8 {
        self as u8
    }

    pub const fn from_byte(value: u8) -> Option<Self> {
        match value {
            0 => Some(Self::Click),
            1 => Some(Self::Press),
            _ => None,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Click => "click",
            Self::Press => "press",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "click" => Some(Self::Click),
            "press" => Some(Self::Press),
            _ => None,
        }
    }
}

/// 体感使用模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MotionUseMode {
    Fps = 0,
    Racer = 1,
}

impl MotionUseMode {
    pub const fn as_byte(self) -> u8 {
        self as u8
    }

    pub const fn from_byte(value: u8) -> Option<Self> {
        match value {
            0 => Some(Self::Fps),
            1 => Some(Self::Racer),
            _ => None,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Fps => "fps",
            Self::Racer => "racer",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "fps" => Some(Self::Fps),
            "racer" => Some(Self::Racer),
            _ => None,
        }
    }
}

/// 体感映射配置(8 字节:137..145)。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MotionConfig {
    pub map_type: MotionMapType,
    pub enable_key1: u8,
    pub enable_type: MotionEnableType,
    pub dead_zone: u8,
    pub sensitivity: u8,
    pub use_mode: MotionUseMode,
    pub enable_key2: u8,
}

impl MotionConfig {
    /// 出厂默认体感配置(关闭)。
    pub const fn factory_default() -> Self {
        Self {
            map_type: MotionMapType::Off,
            enable_key1: 0xFF,
            enable_type: MotionEnableType::Click,
            dead_zone: 4,
            sensitivity: 25,
            use_mode: MotionUseMode::Fps,
            enable_key2: 0xFF,
        }
    }

    fn parse(bytes: &[u8]) -> Result<Self, GamepadConfigError> {
        let map_type =
            MotionMapType::from_byte(bytes[0]).ok_or(GamepadConfigError::InvalidEnum {
                field: "motion.map_type",
                value: bytes[0],
            })?;
        let enable_type =
            MotionEnableType::from_byte(bytes[2]).ok_or(GamepadConfigError::InvalidEnum {
                field: "motion.enable_type",
                value: bytes[2],
            })?;
        let use_mode =
            MotionUseMode::from_byte(bytes[6]).ok_or(GamepadConfigError::InvalidEnum {
                field: "motion.use_mode",
                value: bytes[6],
            })?;
        Ok(Self {
            map_type,
            enable_key1: bytes[1],
            enable_type,
            dead_zone: bytes[3],
            sensitivity: bytes[4].max(bytes[5]),
            use_mode,
            enable_key2: bytes[7],
        })
    }

    fn to_bytes(self) -> [u8; MOTION_LEN] {
        [
            self.map_type.as_byte(),
            self.enable_key1,
            self.enable_type.as_byte(),
            self.dead_zone,
            self.sensitivity,
            self.sensitivity,
            self.use_mode.as_byte(),
            self.enable_key2,
        ]
    }
}

/// 单侧握把马达配置(4 字节)。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MotorConfig {
    pub enabled: bool,
    pub min: u8,
    pub max: u8,
    pub scale: u8,
}

impl MotorConfig {
    pub const fn factory_default() -> Self {
        Self {
            enabled: true,
            min: 0,
            max: 100,
            scale: 100,
        }
    }

    fn parse(bytes: &[u8]) -> Self {
        Self {
            enabled: bytes[0] == 0,
            min: bytes[1].min(bytes[2]),
            max: bytes[1].max(bytes[2]),
            scale: bytes[3],
        }
    }

    fn to_bytes(self) -> [u8; 4] {
        [
            u8::from(!self.enabled),
            self.min,
            self.max,
            self.scale,
        ]
    }
}

/// 握把震动配置(9 字节:145..154)。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GripVibrationConfig {
    pub enabled: bool,
    pub left: MotorConfig,
    pub right: MotorConfig,
}

impl GripVibrationConfig {
    pub const fn factory_default() -> Self {
        Self {
            enabled: true,
            left: MotorConfig::factory_default(),
            right: MotorConfig::factory_default(),
        }
    }

    fn parse(bytes: &[u8]) -> Self {
        Self {
            enabled: bytes[0] == 0,
            left: MotorConfig::parse(&bytes[1..5]),
            right: MotorConfig::parse(&bytes[5..9]),
        }
    }

    fn to_bytes(self) -> [u8; VIBRATION_LEN] {
        let mut out = [0u8; VIBRATION_LEN];
        out[0] = u8::from(!self.enabled);
        out[1..5].copy_from_slice(&self.left.to_bytes());
        out[5..9].copy_from_slice(&self.right.to_bytes());
        out
    }
}

/// `GamepadConfig` 解析错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GamepadConfigError {
    BlobTooShort { len: usize },
    KeyTable(KeyTableError),
    MacroTable(MacroTableError),
    ForceAdapt(String),
    InvalidEnum { field: &'static str, value: u8 },
    InvalidTitle,
    Profile(ProfileError),
}

impl fmt::Display for GamepadConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BlobTooShort { len } => write!(
                f,
                "config blob 只有 {len} 字节,短于 v3.0 最小长度 {CONFIG_V30_LEN}"
            ),
            Self::KeyTable(e) => write!(f, "键表解析失败:{e}"),
            Self::MacroTable(e) => write!(f, "宏区解析失败:{e}"),
            Self::ForceAdapt(e) => write!(f, "ForceAdapt 块解析失败:{e}"),
            Self::InvalidEnum { field, value } => {
                write!(f, "字段 {field} 的枚举字节 {value} 未定义")
            }
            Self::InvalidTitle => write!(f, "标题 UTF-16LE 含孤立代理对"),
            Self::Profile(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for GamepadConfigError {}

/// 790B v3.0 config blob 的统一领域模型。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GamepadConfig {
    pub proto_version: u16,
    pub package_count: u8,
    pub data_version: u16,
    pub keys: KeyTable,
    pub left_stick: StickConfig,
    pub right_stick: StickConfig,
    pub left_trigger: TriggerTravel,
    pub right_trigger: TriggerTravel,
    pub motion: MotionConfig,
    pub vibration: GripVibrationConfig,
    pub left_forceadapt: TriggerAdapter,
    pub right_forceadapt: TriggerAdapter,
    pub macros: MacroTable,
    pub title: String,
    raw: Vec<u8>,
}

impl GamepadConfig {
    /// 解析完整 config blob(至少 790 字节)。
    pub fn parse(blob: &[u8]) -> Result<Self, GamepadConfigError> {
        if blob.len() < CONFIG_V30_LEN {
            return Err(GamepadConfigError::BlobTooShort { len: blob.len() });
        }
        let proto_version = u16::from_le_bytes([blob[0], blob[1]]);
        let package_count = blob[2];
        let data_version = u16::from_be_bytes([
            blob[CONFIG_DATA_VERSION_OFFSET],
            blob[CONFIG_DATA_VERSION_OFFSET + 1],
        ]);
        let keys = KeyTable::parse(blob).map_err(GamepadConfigError::KeyTable)?;
        let left_stick = StickConfig::parse(
            &blob[LEFT_STICK_OFFSET..LEFT_STICK_OFFSET + STICK_LEN],
            "left_stick.curve",
        )?;
        let right_stick = StickConfig::parse(
            &blob[RIGHT_STICK_OFFSET..RIGHT_STICK_OFFSET + STICK_LEN],
            "right_stick.curve",
        )?;
        let left_trigger =
            TriggerTravel::parse(&blob[LEFT_TRIGGER_OFFSET..LEFT_TRIGGER_OFFSET + TRIGGER_TRAVEL_LEN]);
        let right_trigger = TriggerTravel::parse(
            &blob[RIGHT_TRIGGER_OFFSET..RIGHT_TRIGGER_OFFSET + TRIGGER_TRAVEL_LEN],
        );
        let motion = MotionConfig::parse(&blob[MOTION_OFFSET..MOTION_OFFSET + MOTION_LEN])?;
        let vibration =
            GripVibrationConfig::parse(&blob[VIBRATION_OFFSET..VIBRATION_OFFSET + VIBRATION_LEN]);
        let left_forceadapt =
            TriggerAdapter::from_blob(blob, Side::Left).map_err(GamepadConfigError::ForceAdapt)?;
        let right_forceadapt =
            TriggerAdapter::from_blob(blob, Side::Right).map_err(GamepadConfigError::ForceAdapt)?;
        let macros = MacroTable::parse(blob).map_err(GamepadConfigError::MacroTable)?;
        let title = ProfileTitle::decode(blob).ok_or(GamepadConfigError::InvalidTitle)?;

        Ok(Self {
            proto_version,
            package_count,
            data_version,
            keys,
            left_stick,
            right_stick,
            left_trigger,
            right_trigger,
            motion,
            vibration,
            left_forceadapt,
            right_forceadapt,
            macros,
            title,
            raw: blob.to_vec(),
        })
    }

    /// 原始 blob 引用。
    pub fn raw(&self) -> &[u8] {
        &self.raw
    }

    /// 设置标题并校验长度(≤ 10 UCS-2 码元)。
    pub fn set_title(&mut self, title: &str) -> Result<(), ProfileError> {
        ProfileTitle::encode(title)?;
        self.title = title.to_string();
        Ok(())
    }

    /// diff-only 编码回 blob:与 `self.raw` 的新鲜解析逐组对比,
    /// 只对发生变更的组打补丁,未变更组与未建模字节逐字节原样保留。
    pub fn encode(&self) -> Vec<u8> {
        let mut out = self.raw.clone();
        let baseline = Self::parse(&self.raw).expect("raw 经 parse 构造,必可再解析");

        if self.proto_version != baseline.proto_version {
            out[0..2].copy_from_slice(&self.proto_version.to_le_bytes());
        }
        if self.package_count != baseline.package_count {
            out[2] = self.package_count;
        }
        if self.data_version != baseline.data_version {
            out[CONFIG_DATA_VERSION_OFFSET..CONFIG_DATA_VERSION_OFFSET + 2]
                .copy_from_slice(&self.data_version.to_be_bytes());
        }

        let keys_blob = self.keys.to_blob();
        if keys_blob[KEY_TABLE_OFFSET..KEY_TABLE_END] != self.raw[KEY_TABLE_OFFSET..KEY_TABLE_END] {
            out[KEY_TABLE_OFFSET..KEY_TABLE_END]
                .copy_from_slice(&keys_blob[KEY_TABLE_OFFSET..KEY_TABLE_END]);
        }

        if self.left_stick != baseline.left_stick {
            out[LEFT_STICK_OFFSET..LEFT_STICK_OFFSET + STICK_LEN]
                .copy_from_slice(&self.left_stick.to_bytes());
        }
        if self.right_stick != baseline.right_stick {
            out[RIGHT_STICK_OFFSET..RIGHT_STICK_OFFSET + STICK_LEN]
                .copy_from_slice(&self.right_stick.to_bytes());
        }

        if self.left_trigger != baseline.left_trigger {
            out[LEFT_TRIGGER_OFFSET..LEFT_TRIGGER_OFFSET + TRIGGER_TRAVEL_LEN]
                .copy_from_slice(&self.left_trigger.to_bytes());
        }
        if self.right_trigger != baseline.right_trigger {
            out[RIGHT_TRIGGER_OFFSET..RIGHT_TRIGGER_OFFSET + TRIGGER_TRAVEL_LEN]
                .copy_from_slice(&self.right_trigger.to_bytes());
        }

        if self.motion != baseline.motion {
            out[MOTION_OFFSET..MOTION_OFFSET + MOTION_LEN]
                .copy_from_slice(&self.motion.to_bytes());
        }

        if self.vibration != baseline.vibration {
            out[VIBRATION_OFFSET..VIBRATION_OFFSET + VIBRATION_LEN]
                .copy_from_slice(&self.vibration.to_bytes());
        }

        if self.left_forceadapt != baseline.left_forceadapt {
            self.left_forceadapt.write_into(&mut out, Side::Left);
        }
        if self.right_forceadapt != baseline.right_forceadapt {
            self.right_forceadapt.write_into(&mut out, Side::Right);
        }

        let macros_blob = self.macros.to_blob();
        if macros_blob[MACRO_REGION_OFFSET..MACRO_REGION_END]
            != self.raw[MACRO_REGION_OFFSET..MACRO_REGION_END]
        {
            out[MACRO_REGION_OFFSET..MACRO_REGION_END]
                .copy_from_slice(&macros_blob[MACRO_REGION_OFFSET..MACRO_REGION_END]);
        }

        if self.title != baseline.title
            && let Ok(encoded) = ProfileTitle::encode(&self.title)
        {
            out[TITLE_OFFSET..TITLE_END].copy_from_slice(&encoded);
        }

        out
    }

    /// 重置为出厂默认(保留 `title`,重置键表/摇杆/扳机行程/ForceAdapt/体感/握把震动/宏区)。
    pub fn reset_to_factory(&mut self) {
        for idx in 0..=KeyId::MAX_INDEX {
            if let Some(key) = KeyId::from_index(idx) {
                self.keys.set_target(key, KeyTarget::Identity);
                self.keys.set_turbo(key, TurboEnable::Close, 0);
            }
        }
        self.left_stick.apply_curve_preset(StickCurve::Default);
        self.right_stick.apply_curve_preset(StickCurve::Default);
        self.left_trigger = TriggerTravel::factory_default();
        self.right_trigger = TriggerTravel::factory_default();
        let normal = AdapterConfig::Normal
            .to_block()
            .expect("Normal 预设必合法");
        self.left_forceadapt = normal;
        self.right_forceadapt = normal;
        self.motion = MotionConfig::factory_default();
        self.vibration = GripVibrationConfig::factory_default();
        self.macros
            .set_macros(&[])
            .expect("空宏表必合法");
    }
}
