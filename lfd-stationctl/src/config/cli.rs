//! `lfd-stationctl config` 子命令的 CLI 参数解析、文件装载与帮助文案
//! (工单 12)。只关心命令行形态与文件读盘,不碰设备。
//!
//! 槽位口径只有一份:[`parse_slot_value`] 统一整数解析与 0–7 区间
//! 校验(0–3 = 手柄配置档,4–7 = NS 模式 profile),restore/save 的
//! `--slot` 选项与 dump/import-fdg 的位置参数槽位都调它。

use super::device::{RESTORE_SLOT_MAX, RestoreRequest};
use super::dump_file::parse_dump_file;

/// `lfd-stationctl config restore` 的参数(文件装载前)。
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

/// `lfd-stationctl config save` 的参数。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveArgs {
    /// 目标槽(缺省 0;与 dump 的口径一致 0–7)。
    pub slot: u8,
    /// `--yes`:二次确认(第二道,第一道是写入时的 --yes)。
    pub yes: bool,
}

/// 解析一个槽位参数值:整数 + 0–[`RESTORE_SLOT_MAX`] 区间。
///
/// restore/save 的 `--slot` 与 dump/import-fdg 的位置参数槽位共用
/// 这一份解析——区间校验只此一处,不再各写各的。
pub fn parse_slot_value(value: &str) -> Result<u8, String> {
    let parsed: i64 = value
        .parse()
        .map_err(|_| format!("槽位需要整数,实际 {value:?}"))?;
    if !(0..=i64::from(RESTORE_SLOT_MAX)).contains(&parsed) {
        return Err(format!(
            "槽位必须在 0–{RESTORE_SLOT_MAX}(0–3 = 手柄配置档,4–7 = NS 模式 profile),实际 {value}"
        ));
    }
    Ok(parsed as u8)
}

/// 位置参数形态的槽位:`dump [槽位]` / `import-fdg <文件> [槽位]`,
/// 缺省 0。与 `--slot` 选项共用 [`parse_slot_value`] 的区间口径。
pub fn parse_slot_positional(arg: Option<&str>) -> Result<u8, String> {
    parse_slot_value(arg.unwrap_or("0"))
}

/// "只收槽位"的 show 形态:`[槽]` 位置参数或 `--slot N`,缺省 0
/// (keymap/macro 的 show 共用;第二个位置参数与未知选项拒绝)。
pub fn parse_slot_only_args(args: &[String]) -> Result<u8, String> {
    let mut slot: Option<u8> = None;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--slot" => {
                let v = it.next().ok_or("--slot 需要值")?;
                slot = Some(parse_slot_value(v)?);
            }
            other if !other.starts_with('-') && slot.is_none() => {
                slot = Some(parse_slot_value(other)?);
            }
            other => {
                return Err(format!(
                    "无法识别的参数 {other:?}(show 只收 [槽] 或 --slot N)"
                ));
            }
        }
    }
    Ok(slot.unwrap_or(0))
}

/// 解析 `lfd-stationctl config restore` 的参数(不含子命令名)。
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
                slot = Some(parse_slot_value(value)?);
            }
            other if other.starts_with("--") => {
                return Err(format!("未知选项:{other}(见 lfd-stationctl config --help)"));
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
                 基线备份写回——请先在拿到新手柄时执行 lfd-stationctl config dump 导出一份\
                 作为出厂基线,再 config restore --factory <基线文件> --yes"
                    .to_string(),
            );
        }
        None => {
            return Err(
                "缺少备份文件:restore <文件.ap4dump>(由 lfd-stationctl config dump 导出)"
                    .to_string(),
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

/// 解析 `lfd-stationctl config save` 的参数(不含子命令名)。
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
                slot = parse_slot_value(value)?;
            }
            other if other.starts_with("--") => {
                return Err(format!("未知选项:{other}(见 lfd-stationctl config --help)"));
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
                 只能基线回写——请在拿到新手柄时先执行 lfd-stationctl config dump 导出基线",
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

/// `lfd-stationctl config` 的帮助文案(危险分级:config 写 = 需确认,
/// flash 保存 = 二次确认;恢复出厂 = 基线回写,无设备端命令)。
pub fn config_usage() -> String {
    "用法:lfd-stationctl config <子命令>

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
  title get [槽]
                 读配置档标题(blob 770..789,UTF-16LE,至多 10 个
                 UCS-2 码元)。缺省槽 0。纯读。
  title set <槽> <名> [--yes]
                 改配置档标题:先 diff 当前与目标,--yes 才写入(危险
                 分级:config 写 = 需确认);只动标题 20 字节,LED 原样
                 回写;断电丢失,需 config save 固化。标题超 10 个 UCS-2
                 码元(emoji 等增补平面字符每个占 2)前置拒绝。
  use <槽>       切换激活配置档(05 50 05 <槽>):灯效/映射立即跟随新槽;
                 切换即时生效、不涉及 blob 写,无需 save。若该槽有未保存
                 (未 config save)的写入修改,切换生效的配置以该槽 flash
                 内容为准(保守口径)。槽 0–3 手柄档、4–7 NS 档。
  list           列出 8 槽标题 + 当前激活标记(查询 05 EB A0 在最前——
                 游标语义:仅在一连串槽读之前可信);逐槽只读 config
                 不读 LED;枚举后自动重发 05 50 05 恢复激活槽。纯读。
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
