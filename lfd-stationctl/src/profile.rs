//! `config title/use/list` 子命令(M4-5 工单 02):配置档槽位标题的
//! 查看/改名、激活槽切换与 8 槽列表。
//!
//! 语义全部来自 [`lfd_station_protocol::profile`](协议层工单 01):
//! 标题 = config blob 770..789 的 UTF-16LE(≤10 码元);切换 =
//! `05 50 05 <slot>`;当前槽查询 = `05 EB A0`(游标语义:**仅在一连串
//! 槽读之前可信**——读过任何槽之后它报告的是最后读的槽)。
//!
//! `title set` 复用既有 config/LED 写路径(diff + `--yes` 门禁、断电
//! 文案,与 `config restore`/`keymap set` 同一套写纪律);`config list`
//! 只读 config 不读 LED(T11 读序纪律:"LED 读后紧接同 id 的 config
//! 读返回上一次 config"的陷阱不出现),且**先**查询激活槽再逐槽读。

use std::io;

use lfd_station_protocol::profile::{
    MAX_SLOT, ProfileBlob, ProfileTitle, SWITCH_ACK_ECHO, encode_query_active, encode_switch_slot,
    parse_active_slot,
};

use crate::config::{
    RestoreDiff, parse_slot_value, read_config_blob, read_led_blob, write_config_blob,
    write_led_blob,
};
use crate::transport::CommandTransport;

/// `config title get`:读指定槽的 config blob,渲染标题(770..789 的
/// UTF-16LE;空标题与畸形 UTF-16 如实区分)。
pub fn run_title_get(transport: &mut dyn CommandTransport, slot: u8) -> io::Result<String> {
    let blob = read_config_blob(transport, slot)?;
    let profile =
        ProfileBlob::parse(&blob).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let shown = match profile.read_title() {
        Some(title) if title.is_empty() => "(空,该槽未命名)".to_string(),
        Some(title) => format!("{title:?}"),
        None => "(无法解码——标题区含畸形 UTF-16)".to_string(),
    };
    Ok(format!("槽 {slot} 的标题:{shown}"))
}

/// 一次 `config title set` 请求(CLI 层已解析,标题长度已前置校验)。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TitleSetRequest {
    pub slot: u8,
    pub title: String,
    pub yes: bool,
}

/// 解析 `config title set …` 形态(含开头的 `set` 单词)。
///
/// 形态:`set <槽> <名> [--yes]`。槽位区间与标题码元上限(≤10 个
/// UCS-2 码元,emoji 占 2)都在解析层前置拒绝——打开设备、发任何帧
/// 之前就给人话错误。
pub fn parse_title_set_args(args: &[String]) -> Result<TitleSetRequest, String> {
    let mut it = args.iter();
    if it.next().map(String::as_str) != Some("set") {
        return Err(format!(
            "title 参数形态:lfd-stationctl config title set <槽> <名> [--yes] 或 title get [槽](实际 {:?})",
            args.first()
        ));
    }
    let slot_word = it.next().ok_or("缺少槽:0–7(0–3 手柄档,4–7 NS 档)")?;
    let slot = parse_slot_value(slot_word)?;
    let title = it
        .next()
        .ok_or("缺少标题:至多 10 个 UCS-2 码元(emoji 等增补平面字符每个占 2)")?
        .clone();
    let mut yes = false;
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--yes" => yes = true,
            other => {
                return Err(format!("无法识别的参数 {other:?}(可用:--yes)"));
            }
        }
    }
    // 前置校验标题长度:超限在打开设备之前拒绝(协议层同一份判据)
    ProfileTitle::encode(&title).map_err(|e| e.to_string())?;
    Ok(TitleSetRequest { slot, title, yes })
}

/// `config title set`:只改 config blob 770..789 这 20 字节,复用
/// restore 的 diff/门禁/写路径纪律(读 config+LED → 结构化编辑 →
/// diff → `--yes` → 写 config + LED → 断电文案)。
pub fn run_title_set(
    transport: &mut dyn CommandTransport,
    req: &TitleSetRequest,
) -> io::Result<String> {
    let current_config = read_config_blob(transport, req.slot)?;
    let current_led = read_led_blob(transport, req.slot)?;

    let mut profile = ProfileBlob::parse(&current_config)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    profile
        .write_title(&req.title)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
    let target_blob = profile.to_blob();

    let diff = RestoreDiff::compare(&current_config, &target_blob, &current_led, &current_led);
    let mut out = format!("目标:槽 {} 标题 → {:?}\n", req.slot, req.title);
    out.push_str("当前 vs 目标差异:\n");
    out.push_str(diff.rendered());

    if !req.yes {
        out.push_str(
            "未写入:以上差异仅展示。确认后加 --yes 才会写入\
             (危险分级:config 写 = 需确认)。\n",
        );
        return Ok(out);
    }
    if diff.is_noop() {
        out.push_str("当前标题与目标一致,无需写入。\n");
        return Ok(out);
    }

    let (cfg_acks, cfg_total) = write_config_blob(transport, req.slot, &target_blob)?;
    // LED 未变,原样回写以保持与 restore 相同的落盘路径(config→LED)
    let (led_acks, led_total) = write_led_blob(transport, req.slot, &current_led)?;
    out.push_str(&format!(
        "已写入槽 {}:config blob {cfg_acks}/{cfg_total} 块 ack + LED blob {led_acks}/{led_total} 块 ack(原样回写)。\n\
         注意:写入尚未保存到 flash——**断电/重启后本次修改会丢失**;确认生效后\
         执行 lfd-stationctl config save --yes 保存到 flash(第二道确认)。\n",
        req.slot,
    ));
    Ok(out)
}

/// 解析 `config use <槽>`(不含子命令名):恰一个 0–7 槽号。
pub fn parse_use_args(args: &[String]) -> Result<u8, String> {
    let slot = match args {
        [slot] => slot,
        [] => return Err("缺少槽:config use <槽>(0–3 手柄档,4–7 NS 档)".to_string()),
        other => {
            return Err(format!(
                "use 只收一个槽号参数,实际 {other:?}(0–3 手柄档,4–7 NS 档)"
            ));
        }
    };
    parse_slot_value(slot)
}

/// `config use <槽>`:发 `05 50 05 <slot>` 切换激活配置档。
///
/// ack 判别走 flash 族的 payload 回显([`SWITCH_ACK_ECHO`] = `[50, 05]`
/// 在 r[3..],按 `05 50 02` 实测形态类推,实机待验)。切换本身即时
/// 生效、不涉及 blob 写——protocol.md 只把 save(05 50 03)语义挂在
/// blob 修改上,切换不需要 save;若目标槽有未保存(未 `config save`)
/// 的写入修改,切换后生效的配置按保守口径以该槽 flash 内容为准。
pub fn run_use(transport: &mut dyn CommandTransport, slot: u8) -> io::Result<String> {
    let frame = encode_switch_slot(slot).map_err(invalid_input)?;
    transport.transact_payload_echo(&frame, &SWITCH_ACK_ECHO)?;
    Ok(format!(
        "已请求切换激活槽 → 槽 {slot}(0–3 手柄档,4–7 NS 档):灯效/映射立即跟随新槽。\n\
         断电语义:切换本身即时生效、不涉及 blob 写,也无需 config save——\
         保存语义只挂在 blob 修改(如 title set)上。\n\
         保守提示:若槽 {slot} 的 blob 有未保存(写入后未 config save)的修改,\
         切换后生效的配置以该槽 flash 里的内容为准。"
    ))
}

/// ProfileError → io 错误的展示层转换。
fn invalid_input(e: lfd_station_protocol::profile::ProfileError) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, e)
}

/// `config list`:8 槽标题全列 + 当前激活标记。
///
/// 读序纪律(三条,全部成文于协议层 profile 模块):
/// 1. **激活槽查询最先发**——`05 EB A0` 的游标语义决定它只在任何 blob
///    读之前可信;超时或应答形状不符时降级(不标激活、如实说明,
///    mac app 同样在超时回退到记住的槽位);
/// 2. 逐槽读 config blob、**只读 config 不读 LED**(T11:"LED 读后紧接
///    同 id 的 config 读返回上一次 config"的陷阱不出现);
/// 3. 枚举后**重发 `05 50 05` 恢复用户所选槽**——读会把设备游标移到
///    最后读的槽(mac 实测 caveat:枚举 profile 后必须重新应用用户
///    所选槽)。
pub fn run_list(transport: &mut dyn CommandTransport) -> io::Result<String> {
    let active = query_active_slot(transport)?;

    let mut titles: Vec<Option<String>> = Vec::with_capacity(usize::from(MAX_SLOT) + 1);
    for slot in 0..=MAX_SLOT {
        let blob = read_config_blob(transport, slot)?;
        let title = ProfileBlob::parse(&blob)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?
            .read_title();
        titles.push(title);
    }

    // 枚举后恢复用户所选槽:查询成功时知道该恢复谁;ack 未等到只提示
    // 不报错(列表本身是纯读,已经完成)
    let restore_note = match active {
        Some(slot) => match transport.transact_payload_echo(
            &encode_switch_slot(slot).map_err(invalid_input)?,
            &SWITCH_ACK_ECHO,
        ) {
            Ok(_) => format!(
                "读序说明:激活槽查询(05 EB A0)在最前——其游标语义仅在一连串槽读之前可信;\
                 逐槽只读 config 不读 LED。列表读取会把设备游标移到最后读的槽,\
                 已重发 05 50 05 恢复激活槽 {slot}。"
            ),
            Err(_) => format!(
                "读序说明:激活槽查询(05 EB A0)在最前——其游标语义仅在一连串槽读之前可信;\
                 逐槽只读 config 不读 LED。**恢复激活槽 {slot} 的重发(05 50 05)未等到 ack**\
                 ——设备游标可能停在最后读的槽({MAX_SLOT}),若灯效/映射异常,\
                 请执行 lfd-stationctl config use {slot} 切回。"
            ),
        },
        None => format!(
            "当前激活槽:未知——查询(05 EB A0)未按推定形状应答(r[1]=EB r[2]=A0 r[3]=槽,\
             按 mac protocol.md 推定、SS4 反编译另有形状,实机待验,见 docs/verified.md)。\
             列表读取会把设备游标移到最后读的槽({MAX_SLOT});若灯效/映射异常,\
             请执行 lfd-stationctl config use <槽> 切回。"
        ),
    };

    let mut out = String::from("配置档列表(0–3 = 手柄档,4–7 = NS 档):\n");
    for (slot, title) in titles.iter().enumerate() {
        let (marker, tail) = if Some(slot as u8) == active {
            ("* ", " ← 当前激活")
        } else {
            ("  ", "")
        };
        let shown = match title {
            Some(t) if t.is_empty() => "(空)".to_string(),
            Some(t) => t.clone(),
            None => "(无法解码)".to_string(),
        };
        out.push_str(&format!("{marker}槽 {slot}:{shown}{tail}\n"));
    }
    out.push_str(&restore_note);
    Ok(out)
}

/// 查询当前激活槽:应答形状不符或设备静默(超时)都降级为 `None`
/// (形状按 mac protocol.md 推定,实机待验);其他错误(拔线等)照常
/// 上抛——后续读会给出真实原因。
fn query_active_slot(transport: &mut dyn CommandTransport) -> io::Result<Option<u8>> {
    let reply = match transport.transact(&encode_query_active()) {
        Ok(reply) => reply,
        Err(e) if e.kind() == io::ErrorKind::TimedOut => return Ok(None),
        Err(e) => return Err(e),
    };
    // 应答槽号 > 7 视为形状推定不成立(与 8 槽编号矛盾),同样降级
    Ok(parse_active_slot(&reply).filter(|&slot| slot <= MAX_SLOT))
}
