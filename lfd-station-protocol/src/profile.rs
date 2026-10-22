//! config(790 B)blob 的槽位标题与激活槽命令:profile 域模型与编解码。
//!
//! 事实来源:mac 项目 `docs/protocol.md` §3 命令表(Current config slot /
//! Switch active config 行)、§5 布局表 `770..789 20 title, UTF-16LE`,
//! 笔记 06 §3.2/§4(同一逐字表,在 Apex 4 出厂 profile 上验证):
//!
//! - **标题**:config blob offset 770..789(20 字节)UTF-16LE,即至多
//!   10 个 UCS-2 码元,尾部零填充(参考实现 FlydigiKit
//!   `GamepadConfig` 的 title 读写)。增补平面字符(emoji 等)是一对
//!   码元,占 2 个名额。
//! - **切换激活槽**:DInput `05 50 05 <slot>`(实测 0→1→0 验证过);
//!   ack 回显 50(flash 族应答不走 byte-15 回显,payload 回显对齐在
//!   偏移 3,见 [`crate::command::CMD_FLASH`])。
//! - **当前槽查询**:DInput `05 EB A0` → `r[1]=EB r[2]=A0 r[3]=slot`。
//!   **游标语义:仅在一连串槽读之前可信**——`EB A0` 报告的是"最后
//!   读的槽",读过任何槽之后它不再等于用户激活的槽(mac 实测 caveat:
//!   app 在超时回退到记住的槽位,枚举 profile 后必须重发 `05 50 05`
//!   重新应用用户所选槽)。
//!
//! 槽位编号:0..=3 = 手柄档,4..=7 = Nintendo Switch 模式档(笔记 06
//! §2),共 8 槽,槽号 > 7 一律前置拒绝。
//!
//! 编辑纪律照 keymap/macros 模块:持整份 blob,写标题只重写 770..789
//! 这 20 字节,其余字节逐字节保留。

/// 标题区在 config blob 内的起始偏移。
pub const TITLE_OFFSET: usize = 770;

/// 标题区长度(20 字节)。
pub const TITLE_LEN: usize = 20;

/// 标题区结束偏移(不含)。
pub const TITLE_END: usize = TITLE_OFFSET + TITLE_LEN;

/// 标题至多的 UCS-2 码元数(20 字节 ÷ 2)。
pub const TITLE_MAX_CODE_UNITS: usize = TITLE_LEN / 2;

/// 槽位标题(offset 770..789,UTF-16LE,≤10 码元)的编解码。
pub struct ProfileTitle;

impl ProfileTitle {
    /// 从 config blob 解码标题:读 770..789 的 10 个 UTF-16LE 码元,
    /// 剥掉尾部零填充。
    ///
    /// 返回 `None` 的情况(blob 短于 790、码元里含孤立代理对)宁可
    /// 拒绝也不猜语义;空标题(全零)是合法的空字符串。
    pub fn decode(blob: &[u8]) -> Option<String> {
        if blob.len() < TITLE_END {
            return None;
        }
        let units: Vec<u16> = blob[TITLE_OFFSET..TITLE_END]
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        // 尾部零填充剥掉:从尾向头找最后一个非零码元,截到它为止。
        let end = units
            .iter()
            .rposition(|&unit| unit != 0)
            .map_or(0, |last| last + 1);
        String::from_utf16(&units[..end]).ok()
    }
}
