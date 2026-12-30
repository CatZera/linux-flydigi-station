//! vendor 命令通道(05 系)的出帧编码与应答判别。
//!
//! 事实来源:flydigi-apex4-linux `docs/PROTOCOL.md` "Command channel" 章节
//! 与参考实现 `lfd-stationds5/legacy.py`(全部实测自真机):
//!
//! - 出帧 = 12 字节 `[0x05, cmd, args...]`,零填充,写 DInput vendor 接口;
//! - 应答不是独立 report:它混在同一个 `0x04` 输入流里,以 byte 15 的
//!   命令回显标识(见 [`command_echo``])。

/// 命令帧 report id(`05` 系输出报告)。
pub const CMD_REPORT_ID: u8 = 0x05;

/// 命令帧总长:12 字节,不足零填充。
pub const COMMAND_FRAME_LEN: usize = 12;

/// 分块写帧总长:14 字节(`05 <cmd> <10 B 数据> A0 <idx>` 或 start 帧
/// 零填充到同长;参考实现 Framing.swift `DInput.writeParcels`)。
pub const PARCEL_FRAME_LEN: usize = 14;

/// 分块帧里的"指定配置槽"标记字节。
pub const SPECIFY_CONFIG_ID: u8 = 0xa0;

/// 读 LED blob 命令(`05 E5 <cfgId>`,229)。
pub const CMD_READ_LED_BLOB: u8 = 229;

/// 写 LED blob start 命令(`05 E7 <cfgId> <N>`,231)。
pub const CMD_WRITE_LED_START: u8 = 231;

/// 写 LED blob 数据命令(`05 33 <10 B> A0 <idx>`,51)。
pub const CMD_WRITE_LED_DATA: u8 = 51;

/// 写 config blob start 命令(`05 EA <N> A0 <cfgId>`,234;笔记 06 §4)。
///
/// 参数序与 LED 相反:config 的 start 是 parcel 数在前、A0 标记随后、
/// cfgId 在第 5 字节。实测 `EA` 与 `EF` 都能工作(同 `EA` ack 标签),
/// 保留 `EA`。
pub const CMD_WRITE_CONFIG_START: u8 = 234;

/// 写 config blob 数据命令(`05 22 <10 B> A0 <idx>`,34;笔记 06 §4)。
pub const CMD_WRITE_CONFIG_DATA: u8 = 34;

/// 配置档 flash 操作族(`05 50 <子命令>`,笔记 06 §4):
/// `05 50 02 <cfgId>` 查随机 id(即 config blob 的 dataVersion)、
/// `05 50 03 <hi> <lo>` 保存到 flash(id = 随机 id + 1)、
/// `05 50 05 <slot>` 激活配置。应答不走 byte-15 回显,以偏移 3 的
/// payload 回显对齐(同 F2 族)。
pub const CMD_FLASH: u8 = 0x50;

/// flash 族子命令:查随机 id(`05 50 02 <cfgId>` → payload
/// `[80, 2, hi, lo, cfg]` 在 `r[3..]`)。
pub const FLASH_SUB_RANDOM_ID: u8 = 0x02;

/// flash 族子命令:保存到 flash(`05 50 03 <hi> <lo>`,id = 随机 id + 1;
/// 应答 `r[5]==1` 为成功)。不保存则断电丢失。
pub const FLASH_SUB_SAVE: u8 = 0x03;

/// flash 族子命令:激活配置(`05 50 05 <slot>`;实测 0→1→0 验证,
/// protocol.md §3 "Switch active config" 行)。应答同族走偏移 3 的
/// payload 回显(子命令回显在 `r[4]`,由 `50 02` 实测形态类推,
/// 实机待验)。
pub const FLASH_SUB_ACTIVATE: u8 = 0x05;

/// 输入流 report id(`04` 系,命令应答也住在这里)。
pub const INPUT_REPORT_ID: u8 = 0x04;

/// 输入 report 最小长度:短于此的不是输入流帧。
pub const MIN_INPUT_REPORT_LEN: usize = 32;

/// 输入流中命令回显所在的字节偏移(0 起,report id 计为偏移 0)。
pub const ECHO_OFFSET: usize = 15;

/// 设备信息命令(236 = `0xEC`)。
pub const CMD_GET_DEVICE_INFO: u8 = 236;

/// 震动命令(15 = `0x0F`),参考实现 `CMD_HAPTIC`(legacy.py L40–L45)。
///
/// 参数 `[left, right]` 各 0..255,写 DInput vendor 接口;`[0, 0]` 即停震
/// (XInput 变体有显式停震 `A5 12 00 00`,mac protocol.md §3 L57,DInput
/// 按同构默认,实机待验)。参考实现把本命令当 fire-and-forget:0x0F 不在
/// 回显集合里,不应等应答。
pub const CMD_HAPTIC: u8 = 0x0f;

/// 切换 USB 模式命令(237 = `0xED`):DInput → XInput。
///
/// mac protocol.md §1 "Software mode switch"(2026-09-04 真机验证):
/// `05 ED` 发出后设备重枚举为 `045e:028e`(XInput,屏幕上传通道)。
/// 0xED 不在回显集合里,且设备随即消失重枚举——发送侧 fire-and-forget,
/// 不等应答(上层改为轮询 XInput 枚举)。
pub const CMD_SWITCH_MODE: u8 = 237;

/// 睡眠时间/屏幕设置命令族(242 = `0xF2`)。
///
/// 材料对该族子命令的分工说法不一(笔记 08 #9):sleep 读 = `05 F2 03`、
/// 写 = `05 F2 02 <t>` 有两处独立出处且一处标 "set verified"
/// (mac protocol.md §3 L54、SS4 分析 §4.2 L138),作为本实现的默认;
/// status bar 的读写方向材料冲突,不在本族实现范围,实机再裁决。
pub const CMD_SLEEP_TIME: u8 = 0xf2;

/// 睡眠时间**读**子命令:`05 F2 03`。
pub const SLEEP_SUB_GET: u8 = 0x03;

/// 睡眠时间**写**子命令:`05 F2 02 <t>`。
pub const SLEEP_SUB_SET: u8 = 0x02;

/// 模组版本查询命令(`05 F5 01`)。
pub const CMD_MODULE_VERSIONS: u8 = 0xf5;
/// 模组版本查询子命令。
pub const MODULE_VERSIONS_SUB: u8 = 0x01;

/// ADC 校准窗口命令(`05 E2 01` 开启 / `05 E2 02` 关闭)。
pub const CMD_ADC_CALIBRATION: u8 = 0xe2;

/// DeviceType 84 = Apex 4。
pub const DEVICE_TYPE_APEX4: u8 = 84;

/// 电量满级:0..5 共 5 级(是等级,不是百分比)。
pub const BATTERY_MAX_LEVEL: u8 = 5;

/// 电量"充电中"哨兵值。
pub const BATTERY_CHARGING: u8 = 6;

/// 一条 236 应答解码出的设备信息。
///
/// 字段偏移照抄 PROTOCOL.md "Device info reply" 表(逐字段实测):
/// byte 3 DeviceType、5–8 MAC、9/10 固件、11 电量、12 CPU、
/// 13 连接类型、14 运动传感器型号。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceInfo {
    /// 84 = Apex 4(`DEVICE_TYPE_APEX4`)。
    pub device_type: u8,
    /// 应答 bytes 5–8。只有 4 字节——参考实现原样打印 `hex(":")`,
    /// 本协议就这么多(见 legacy.py `parse_device_info`)。
    pub mac: [u8; 4],
    /// 固件原始两字节 `[r[9], r[10]]`,展示用 [`Self::firmware_version`]。
    pub firmware: [u8; 2],
    /// 电量等级 0..5;6 = 充电中(不是百分比)。
    pub battery_level: u8,
    /// CPU 型号,2 = `wch ch573`(本机实测值)。
    pub cpu_type: u8,
    /// 连接类型:0 = 2.4G 底座,1 = 有线。
    pub connection: u8,
    /// 运动传感器型号(本机为 2)。
    pub motion_sensor_type: u8,
}

impl DeviceInfo {
    /// 这台设备是不是 Apex 4。
    pub fn is_apex4(&self) -> bool {
        self.device_type == DEVICE_TYPE_APEX4
    }

    /// 电量是否为"充电中"哨兵。
    pub fn battery_charging(&self) -> bool {
        self.battery_level == BATTERY_CHARGING
    }

    /// 固件版本串:两字节按 nibble 展开为 `H2.H1.L2.L1`,先读 byte 10
    /// 再读 byte 9(参考实现 `(data[10], data[9])`;格式出处 SS4 分析 §6
    /// "Version format everywhere is 4 nibbles H2.H1.L2.L1 from two bytes")。
    pub fn firmware_version(&self) -> String {
        let [lo, hi] = self.firmware;
        format!("{}.{}.{}.{}", hi >> 4, hi & 0x0f, lo >> 4, lo & 0x0f)
    }
}

/// 解码一条 236(设备信息)应答。
///
/// `reply` 是完整输入帧(report id `0x04` 计为偏移 0)。回显不是 236、
/// 或帧形态不对时返回 `None`。
pub fn parse_device_info(reply: &[u8]) -> Option<DeviceInfo> {
    if !is_input_report(reply) || reply[ECHO_OFFSET] != CMD_GET_DEVICE_INFO {
        return None;
    }
    Some(DeviceInfo {
        device_type: reply[3],
        mac: [reply[5], reply[6], reply[7], reply[8]],
        firmware: [reply[9], reply[10]],
        battery_level: reply[11],
        cpu_type: reply[12],
        connection: reply[13],
        motion_sensor_type: reply[14],
    })
}

/// 编码一条命令帧:`[0x05, cmd, args...]` 零填充至 12 字节。
///
/// `args` 超过 10 字节时截断(协议帧没有更长的形态,调用方协议错误
/// 在传输层校验报告前缀与长度时兜底)。
pub fn encode_command_frame(cmd: u8, args: &[u8]) -> [u8; COMMAND_FRAME_LEN] {
    let mut frame = [0u8; COMMAND_FRAME_LEN];
    frame[0] = CMD_REPORT_ID;
    frame[1] = cmd;
    for (slot, byte) in frame[2..].iter_mut().zip(args) {
        *slot = *byte;
    }
    frame
}

/// 是否为 0x04 输入流帧(长度 ≥32 且 report id 为 `0x04`)。
///
/// 参考实现 `is_input` 判据(legacy.py L160–L161):应答与普通输入
/// 都是这一形态,区别只在 byte 15。
pub fn is_input_report(data: &[u8]) -> bool {
    data.len() >= MIN_INPUT_REPORT_LEN && data[0] == INPUT_REPORT_ID
}

/// byte 是否属于已知命令回显集合 `(236, 235, 234, 231, 229, 51, 17)`
/// (legacy.py L169,实测所得)。
pub fn is_known_echo(byte: u8) -> bool {
    matches!(byte, 236 | 235 | 234 | 231 | 229 | 51 | 17)
}

/// byte 是否属于**写应答族** `{234, 231, 51}`(`05 EA`/`05 E7`/`05 33`
/// 的 ack 回显标签;笔记 06 §4,DInput 实测)。config 与 LED 的分块写
/// 共用这一族:LED 的 start/data ack 实测都回 231,config 的 ack
/// 实测落在族内。读应答(229/235)与设备信息(236)都不在族里。
pub fn is_write_ack_echo(byte: u8) -> bool {
    matches!(byte, 234 | 231 | 51)
}

/// 一条命令帧是否为**分块写序列帧**、应答因此落在写应答族——即"此命令
/// 帧是否期待写族 ack"的单一判据,传输层的应答等待(按族等还是按字面
/// 回显等)与出帧校验(14 字节形态是否合法)都调它,不各自从帧形状
/// 重新推导。
///
/// 判据(帧形态即 [`PARCEL_FRAME_LEN`] 语义,两种合法形态):
///
/// - start 帧:`05 EA`(config,`05 EA <N> A0 <cfgId>`)或 `05 E7`
///   (LED,`05 E7 <cfgId> <N>`)起头,参数后零填充到 14 字节——零尾
///   只属于这两个写族 start,其余命令没有 14 字节形态;
/// - data parcel 帧:byte 12 是 `A0` 标记([`SPECIFY_CONFIG_ID`],
///   `05 22`/`05 33 <10 B> A0 <idx>`)。
///
/// 分块写事务的 ack 回显落在写应答族 `{234, 231, 51}` 内而不一定是
/// 自己的命令 id(LED 实测 ack 全部回 231;config 实测 acks
/// `r[15]∈{234, 231, 51}`,笔记 06 §4),按族等;其余命令(12 字节)
/// 按字面回显等。
pub fn expects_write_ack(command: &[u8]) -> bool {
    command.len() == PARCEL_FRAME_LEN
        && (matches!(command[1], CMD_WRITE_CONFIG_START | CMD_WRITE_LED_START)
            || command[12] == SPECIFY_CONFIG_ID)
}

/// 写 ack 里 parcel 序号所在的输入帧偏移(笔记 06 §1:DInput 的 ack 在
/// `r[3]`;对照 E5 读 parcel 的序号同样在 r[3]、数据在 r[5..14])。
const WRITE_ACK_INDEX_OFFSET: usize = 3;

/// 解码一条 LED/config 分块写 ack:返回 `r[3]` 的 parcel 序号。
///
/// - 头包 ack 为 `0xFF`;
/// - 数据 parcel ack 是 **1-based** 序号(实测 2026-09-01,fw 6.8.3.0,
///   DInput;笔记 06 §1);
/// - 回显不属于写应答族(或不是输入帧)时返回 `None`。
///
/// config 写与 LED 写共用(blob 分块写的 ack 形态同一),故住在命令
/// 模块与 [`is_write_ack_echo`] 为邻,不在 LED 专属模块。
pub fn parse_led_write_ack(reply: &[u8]) -> Option<u8> {
    let echo = command_echo(reply)?;
    if !is_write_ack_echo(echo) {
        return None;
    }
    Some(reply[WRITE_ACK_INDEX_OFFSET])
}

/// 一帧输入流数据在应答哪条命令;普通输入帧返回 `None`。
///
/// 判据只有一条:byte 15 落在已知回显集合里(PROTOCOL.md "Command
/// channel")。普通输入帧的 byte 15 是加速度计 Z 的低字节(Z 是
/// bytes 15:16 的 int16 LE),偶数帧会碰撞进集合——这是协议固有的
/// 歧义,参考实现同样接受它;消除歧义靠等应答超时重试,不靠二次校验。
pub fn command_echo(data: &[u8]) -> Option<u8> {
    if !is_input_report(data) {
        return None;
    }
    let echo = data[ECHO_OFFSET];
    is_known_echo(echo).then_some(echo)
}

/// 一帧输入流数据是否为 payload 回显在**偏移 3** 的应答。
///
/// F2 族(睡眠时间等)的应答不走 byte-15 回显:实测样本的命令族回显在
/// `r[3]`、子命令回显在 `r[4]`(mac protocol.md §3 L54 "`r[3]=242,
/// r[4]=3/4`";§11 L318–L319 实测 `05 F2 03` 应答 payload = `f2 03 0f ff`)。
/// `prefix` 即期望的 `r[3..]` 前缀(如 `[0xF2, 0x03]`);前缀长于帧可读
/// 部分时不可能匹配。
///
/// 与 byte-15 回显判别一样,这是协议固有的模糊匹配:普通输入帧理论上
/// 可能撞上前缀,甄别靠等待期限内的顺序与调用方语义,不做二次校验。
pub fn is_payload_echo(data: &[u8], prefix: &[u8]) -> bool {
    is_input_report(data) && data[3..].starts_with(prefix)
}

/// 解码一条 `05 F2 03`(睡眠时间读)应答,返回睡眠时间原始值。
///
/// `reply` 是完整输入帧(report id `0x04` 计为偏移 0)。判据:payload
/// 回显 `r[3]=0xF2`、`r[4]=0x03`;值取 `r[5]`——由实测样本 `f2 03 0f ff`
/// 与 GUI 观测值 15 的对应**推导**而来(mac protocol.md §3 L60 的 XInput
/// 读值 `r[17]` observed 15 同值旁证),单位推测为分钟,实机待验
/// (docs/verified.md)。
pub fn parse_sleep_time(reply: &[u8]) -> Option<u8> {
    if !is_payload_echo(reply, &[CMD_SLEEP_TIME, SLEEP_SUB_GET]) {
        return None;
    }
    Some(reply[5])
}

/// 解码一条 `05 50 02 <cfgId>`(查随机 id)应答,返回 `(hi, lo)`。
///
/// payload 回显 `[80, 2, hi, lo, cfg]` 在 `r[3..]`(笔记 06 §4、
/// MP L52):hi/lo 取 `r[5]`/`r[6]`。该值即 config blob 的
/// dataVersion(225..226);保存命令 `05 50 03` 用 id = 随机 id + 1,
/// 字节序是主机侧约定(本项目 BE,固件只回显,笔记 08 #10)。
/// 回显不符或帧形态不对时返回 `None`。
pub fn parse_random_id(reply: &[u8]) -> Option<(u8, u8)> {
    if !is_payload_echo(reply, &[CMD_FLASH, FLASH_SUB_RANDOM_ID]) {
        return None;
    }
    Some((reply[5], reply[6]))
}

/// 编码模组版本查询帧:`05 F5 01` 零填充至 12 字节。
pub fn encode_module_versions_query() -> [u8; COMMAND_FRAME_LEN] {
    encode_command_frame(CMD_MODULE_VERSIONS, &[MODULE_VERSIONS_SUB])
}

/// 编码 ADC 校准窗口开关帧:`05 E2 01`(开启) / `05 E2 02`(关闭),零填充至 12 字节。
pub fn encode_adc_calibration(open: bool) -> [u8; COMMAND_FRAME_LEN] {
    encode_command_frame(CMD_ADC_CALIBRATION, &[if open { 1 } else { 2 }])
}

/// `05 F5 01` 模组版本查询应答(r[3]=0xF5, r[4]=0x01, r[5..15] 为 10 字节载荷)。
/// 对应参考实现 `FlydigiKit/Sources/FlydigiTransport/DeviceSession.swift` 的 `ModuleVersions`:
/// - `trigger`: `raw[0..2]` -> `0.r0.r1hi.r1lo`
/// - `screen`:  `raw[2..4]` -> `0.r2.r3hi.r3lo`
/// - `switch`:  `raw[4..6]` -> `r4hi.r4lo.r5hi.r5lo`
/// - `adc`:     `raw[6..8]` -> `0.r6.r7hi.r7lo`
/// - `nearlink`: `raw[8..10]` -> `r8hi.r8lo.r9hi.r9lo`
///
/// 任意两字节全零表示该模组无版本(`None`)。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleVersions {
    pub trigger: Option<String>,
    pub screen: Option<String>,
    pub switch: Option<String>,
    pub adc: Option<String>,
    pub nearlink: Option<String>,
    pub raw: [u8; 10],
}

fn format_ver_byte_nibbles(b0: u8, b1: u8) -> Option<String> {
    if b0 == 0 && b1 == 0 {
        None
    } else {
        Some(format!("0.{}.{}.{}", b0, b1 >> 4, b1 & 0x0f))
    }
}

fn format_ver_four_nibbles(b0: u8, b1: u8) -> Option<String> {
    if b0 == 0 && b1 == 0 {
        None
    } else {
        Some(format!("{}.{}.{}.{}", b0 >> 4, b0 & 0x0f, b1 >> 4, b1 & 0x0f))
    }
}

/// 解码 `05 F5 01` 模组版本查询应答。
pub fn parse_module_versions(reply: &[u8]) -> Option<ModuleVersions> {
    if !is_payload_echo(reply, &[CMD_MODULE_VERSIONS, MODULE_VERSIONS_SUB]) {
        return None;
    }
    let raw: [u8; 10] = reply[5..15].try_into().ok()?;
    Some(ModuleVersions {
        trigger: format_ver_byte_nibbles(raw[0], raw[1]),
        screen: format_ver_byte_nibbles(raw[2], raw[3]),
        switch: format_ver_four_nibbles(raw[4], raw[5]),
        adc: format_ver_byte_nibbles(raw[6], raw[7]),
        nearlink: format_ver_four_nibbles(raw[8], raw[9]),
        raw,
    })
}
