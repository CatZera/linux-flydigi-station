//! ForceAdapt 扳机 adapter 块的编解码(M4-2)。
//!
//! config blob(790B)的 185..225 是两个扳机各 20 字节的 adapter 块
//! (L=185、R=205)。布局与全部预设字节**逐字取自真机实测**
//! (mac protocol.md §4:pad 自身 "Trig mode" 屏幕菜单写入 adapter 块,
//! fw 6.8.3.0,2026-09-02):
//!
//! ```text
//! byte 0      type:0 Normal / 1 Racing / 2 Recoil / 3 Sniper / 4 Lock / 5 Vibration
//! bytes 1..10 bind:type、filter、scale、params×5、border(mixed border)
//! bytes 10..20 参数区;params[10..15] 按模式解释(见 [`AdapterConfig`])
//! ```
//!
//! 已知边界:实测表只记录到 byte 15,**bytes 16..19 未实测**——菜单预设
//! 填 0,待实机用屏幕菜单设置后 `config dump` 补全(docs/verified.md)。
//! trigger kind 字节(blob 123/130)不动:实测 adapter 块激活不需要它。

/// 左扳机 adapter 块在 790B config blob 中的偏移。
pub const ADAPTER_L_OFFSET: usize = 185;
/// 右扳机 adapter 块在 790B config blob 中的偏移。
pub const ADAPTER_R_OFFSET: usize = 205;
/// 单个 adapter 块长度。
pub const ADAPTER_BLOCK_LEN: usize = 20;

/// 扳机侧。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

impl Side {
    /// 该侧块在 config blob 中的偏移。
    pub fn offset(self) -> usize {
        match self {
            Side::Left => ADAPTER_L_OFFSET,
            Side::Right => ADAPTER_R_OFFSET,
        }
    }
}

/// adapter 块的六种模式(type 字节 0..=5)。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdapterMode {
    Normal,
    Racing,
    Recoil,
    Sniper,
    Lock,
    Vibration,
}

impl AdapterMode {
    /// 从 type 字节解析;6 以上未定义,返回错误不 panic。
    pub fn from_type_byte(b: u8) -> Result<Self, u8> {
        match b {
            0 => Ok(Self::Normal),
            1 => Ok(Self::Racing),
            2 => Ok(Self::Recoil),
            3 => Ok(Self::Sniper),
            4 => Ok(Self::Lock),
            5 => Ok(Self::Vibration),
            other => Err(other),
        }
    }

    /// type 字节。
    pub fn type_byte(self) -> u8 {
        match self {
            Self::Normal => 0,
            Self::Racing => 1,
            Self::Recoil => 2,
            Self::Sniper => 3,
            Self::Lock => 4,
            Self::Vibration => 5,
        }
    }

    /// 人话名(与 pad 屏幕/空间站标签一致;Recoil 的 SS4 标签是"机枪")。
    pub fn label(self) -> &'static str {
        match self {
            Self::Normal => "常规",
            Self::Racing => "赛车",
            Self::Recoil => "后坐力(机枪)",
            Self::Sniper => "狙击",
            Self::Lock => "扳机锁",
            Self::Vibration => "震动(握把同步)",
        }
    }
}

/// bind 块的九字节视图(bytes 1..10)。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BindView {
    pub bind_type: u8,
    pub filter: u8,
    pub scale: u8,
    pub params: [u8; 5],
    pub border: u8,
}

/// 一次 `set` 请求的领域形态:模式 + 按模式命名的参数。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdapterConfig {
    /// params = (start, end);预设全 0。
    Normal,
    /// params = (start, damping, out, 0, 0);SS4 规则:start=0 时 out 强制 0。
    Racing { start: u8, damping: u8 },
    /// params = (start, start_force, strength, freq, out)。
    Recoil {
        start: u8,
        start_force: u8,
        strength: u8,
        freq: u8,
        out: bool,
    },
    /// params = (start, stroke, resistance, 0, out)。
    Sniper {
        start: u8,
        stroke: u8,
        resistance: u8,
        out: bool,
    },
    /// params = (pos, 250, 1, 0, 0)——后四字节固定(250 为实测 blob 值)。
    Lock { pos: u8 },
    /// bind(type 2, filter=block, scale)+ bind params (stroke,1,1,freq,0);
    /// params = (stroke, freq, 1, 90, 0)。
    Vibration {
        block: u8,
        scale: u8,
        stroke: u8,
        freq: u8,
    },
}

impl AdapterConfig {
    /// 按 SS4 UI 范围校验:Racing/Recoil/Sniper 的 start 0–192、其余 1–255;
    /// Lock pos 20–200;Vibration scale 0–200、block 1–255、stroke 1–200、freq 1–255。
    pub fn validate(&self) -> Result<(), String> {
        let start = |v: u8| {
            (v <= 192)
                .then_some(())
                .ok_or_else(|| format!("start 必须在 0–192,实际 {v}"))
        };
        let unit = |name: &str, v: u8| {
            (1..=255)
                .contains(&v)
                .then_some(())
                .ok_or_else(|| format!("{name} 必须在 1–255,实际 {v}"))
        };
        match *self {
            Self::Normal => Ok(()),
            Self::Racing {
                start: s,
                damping: d,
            } => {
                start(s)?;
                unit("damping", d)
            }
            Self::Recoil {
                start: s,
                start_force: f,
                strength: g,
                freq: q,
                ..
            } => {
                start(s)?;
                unit("start_force", f)?;
                unit("strength", g)?;
                unit("freq", q)
            }
            Self::Sniper {
                start: s,
                stroke: t,
                resistance: r,
                ..
            } => {
                start(s)?;
                unit("stroke", t)?;
                unit("resistance", r)
            }
            Self::Lock { pos: p } => (20..=200)
                .contains(&p)
                .then_some(())
                .ok_or_else(|| format!("pos 必须在 20–200,实际 {p}")),
            Self::Vibration {
                block: b,
                scale: c,
                stroke: t,
                freq: q,
            } => {
                unit("block", b)?;
                (c <= 200)
                    .then_some(())
                    .ok_or_else(|| format!("scale 必须在 0–200,实际 {c}"))?;
                (1..=200)
                    .contains(&t)
                    .then_some(())
                    .ok_or_else(|| format!("stroke 必须在 1–200,实际 {t}"))?;
                unit("freq", q)
            }
        }
    }

    /// 编码成 adapter 块:以该模式的菜单预设为模板(bind 块来自实测),
    /// 覆写参数区。
    pub fn to_block(&self) -> Result<TriggerAdapter, String> {
        self.validate()?;
        let mut block = TriggerAdapter::menu_preset(self.mode());
        let out = |flag: bool| u8::from(flag);
        match *self {
            Self::Normal => {}
            Self::Racing {
                start: s,
                damping: d,
            } => {
                let o = u8::from(s > 0); // start=0 时 out 强制 0
                block.bytes[10..15].copy_from_slice(&[s, d, o, 0, 0]);
            }
            Self::Recoil {
                start: s,
                start_force: f,
                strength: g,
                freq: q,
                out: o,
            } => {
                block.bytes[10..15].copy_from_slice(&[s, f, g, q, out(o)]);
            }
            Self::Sniper {
                start: s,
                stroke: t,
                resistance: r,
                out: o,
            } => {
                block.bytes[10..15].copy_from_slice(&[s, t, r, 0, out(o)]);
            }
            Self::Lock { pos: p } => {
                // 第二参数实测 blob 为 0xfa=250(mac protocol.md 的 live 参数串
                // 写 255,与其自家的菜单实测字节矛盾——以实测字节为准)
                block.bytes[10..15].copy_from_slice(&[p, 250, 1, 0, 0]);
            }
            Self::Vibration {
                block: b,
                scale: c,
                stroke: t,
                freq: q,
            } => {
                block.bytes[1] = 2; // bind type 2
                block.bytes[2] = b; // filter = block
                block.bytes[3] = c; // scale
                block.bytes[4..9].copy_from_slice(&[t, 1, 1, q, 0]); // bind params
                block.bytes[10..15].copy_from_slice(&[t, q, 1, 90, 0]);
            }
        }
        Ok(block)
    }

    /// 一行人话描述(进 set 命令的输出头)。
    pub fn describe(&self) -> String {
        match *self {
            Self::Normal => "常规".to_string(),
            Self::Racing {
                start: s,
                damping: d,
            } => format!("赛车(start {s}, damping {d})"),
            Self::Recoil {
                start: s,
                start_force: f,
                strength: g,
                freq: q,
                out: o,
            } => format!(
                "后坐力(start {s}, force {f}, strength {g}, freq {q}, out {})",
                u8::from(o)
            ),
            Self::Sniper {
                start: s,
                stroke: t,
                resistance: r,
                out: o,
            } => format!(
                "狙击(start {s}, stroke {t}, resistance {r}, out {})",
                u8::from(o)
            ),
            Self::Lock { pos: p } => format!("扳机锁(pos {p})"),
            Self::Vibration {
                block: b,
                scale: c,
                stroke: t,
                freq: q,
            } => format!("震动(block {b}, scale {c}, stroke {t}, freq {q})"),
        }
    }

    fn mode(&self) -> AdapterMode {
        match *self {
            Self::Normal => AdapterMode::Normal,
            Self::Racing { .. } => AdapterMode::Racing,
            Self::Recoil { .. } => AdapterMode::Recoil,
            Self::Sniper { .. } => AdapterMode::Sniper,
            Self::Lock { .. } => AdapterMode::Lock,
            Self::Vibration { .. } => AdapterMode::Vibration,
        }
    }
}

/// 一个扳机的 20 字节 adapter 块:原字节持有 + 类型化视图。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TriggerAdapter {
    bytes: [u8; ADAPTER_BLOCK_LEN],
}

impl TriggerAdapter {
    /// 从 config blob 读出指定侧的块。
    #[allow(clippy::unnecessary_wraps)]
    pub fn from_blob(blob: &[u8], side: Side) -> Result<Self, String> {
        let off = side.offset();
        // 不校验 type:未知块原样读出,由 mode() 报错(show 要能显示未知块)
        let bytes: [u8; ADAPTER_BLOCK_LEN] = blob
            .get(off..off + ADAPTER_BLOCK_LEN)
            .ok_or_else(|| {
                format!(
                    "blob 过短(需 ≥{} 字节,实际 {})",
                    off + ADAPTER_BLOCK_LEN,
                    blob.len()
                )
            })?
            .try_into()
            .expect("长度已校验");
        Ok(Self { bytes })
    }

    /// 原字节(20B)。
    pub fn bytes(&self) -> &[u8; ADAPTER_BLOCK_LEN] {
        &self.bytes
    }

    /// 解析模式;未知 type 返回该字节。
    pub fn mode(&self) -> Result<AdapterMode, u8> {
        AdapterMode::from_type_byte(self.bytes[0])
    }

    /// bind 块九字节视图(bytes 1..10)。
    pub fn bind(&self) -> BindView {
        BindView {
            bind_type: self.bytes[1],
            filter: self.bytes[2],
            scale: self.bytes[3],
            params: [
                self.bytes[4],
                self.bytes[5],
                self.bytes[6],
                self.bytes[7],
                self.bytes[8],
            ],
            border: self.bytes[9],
        }
    }

    /// 参数区五字节(params[10..15],按模式解释)。
    pub fn params(&self) -> [u8; 5] {
        [
            self.bytes[10],
            self.bytes[11],
            self.bytes[12],
            self.bytes[13],
            self.bytes[14],
        ]
    }

    /// 写回 blob 指定侧(只动这 20 字节,其余保留)。
    pub fn write_into(&self, blob: &mut [u8], side: Side) {
        let off = side.offset();
        blob[off..off + ADAPTER_BLOCK_LEN].copy_from_slice(&self.bytes);
    }

    /// pad "Trig mode" 屏幕菜单写入的实测预设(该菜单的每模式默认值)。
    ///
    /// bytes 0..16 逐字照抄实测表;**bytes 16..19 实测未记录,填 0**,
    /// 待实机补全(见模块文档)。
    pub fn menu_preset(mode: AdapterMode) -> Self {
        let mut bytes = [0u8; ADAPTER_BLOCK_LEN];
        let (head, tail): (&[u8], [u8; 4]) = match mode {
            AdapterMode::Normal => (
                &[
                    0x00, 0x00, 0x0a, 0x32, 0x64, 0x01, 0xff, 0x46, 0x00, 0xff, 0x00, 0x00, 0x00,
                    0x00, 0x00, 0xff,
                ],
                [0, 0, 0, 0],
            ),
            AdapterMode::Racing => (
                &[
                    0x01, 0x00, 0x0a, 0x32, 0x64, 0x01, 0xff, 0x46, 0x00, 0xff, 0x00, 0x1e, 0x00,
                    0x00, 0x00, 0xff,
                ],
                [0, 0, 0, 0],
            ),
            AdapterMode::Recoil => (
                &[
                    0x02, 0x00, 0x0a, 0x32, 0x64, 0x01, 0xff, 0x46, 0x00, 0xff, 0x00, 0x01, 0x32,
                    0x0f, 0x01, 0xff,
                ],
                [0, 0, 0, 0],
            ),
            AdapterMode::Sniper => (
                &[
                    0x03, 0x00, 0x0a, 0x0a, 0x64, 0x01, 0xff, 0x46, 0x00, 0xff, 0x32, 0x1e, 0x01,
                    0x00, 0x01, 0x00,
                ],
                [0, 0, 0, 0],
            ),
            AdapterMode::Lock => (
                &[
                    0x04, 0x00, 0x0a, 0x0a, 0x64, 0x01, 0xff, 0x46, 0x00, 0xff, 0x28, 0xfa, 0x01,
                    0x00, 0x00, 0x00,
                ],
                [0, 0, 0, 0],
            ),
            AdapterMode::Vibration => (
                &[
                    0x05, 0x02, 0x0a, 0x32, 0x01, 0x01, 0x01, 0x5a, 0x00, 0xff, 0x01, 0x01, 0x01,
                    0x5a, 0x00, 0xff,
                ],
                [0, 0, 0, 0],
            ),
        };
        bytes[..16].copy_from_slice(head);
        bytes[16..].copy_from_slice(&tail);
        Self { bytes }
    }

    /// 扳机锁快捷构造(pos 即菜单的 Trig Lock 位置,20–200)。
    pub fn lock(pos: u8) -> Result<Self, String> {
        AdapterConfig::Lock { pos }.to_block()
    }
}
