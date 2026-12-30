//! `lfd-stationctl led` 子命令:CLI 参数解析与帮助。
//!
//! 执行核(请求构造规则 + 分块写入)自 M4-3 起归
//! [`lfd_stationd::led`](CLI 与守护进程 socket 命令共用),这里保留
//! 参数解析/帮助并按原路径再导出,既有调用方与测试不迁移。

use lfd_station_protocol::led::{DEFAULT_BRIGHTNESS, DEFAULT_SPEED};

pub use lfd_station_device::led::{LED_SLOT_MAX, LedRequest, run_led};

use lfd_station_device::led::build_led_request;

// ---------------------------------------------------------------------------
// CLI 参数解析与帮助。
// ---------------------------------------------------------------------------

/// 解析 `lfd-stationctl led` 的参数(不含子命令名本身),返回写请求。
///
/// 形态:`led <预设> [颜色…] [--speed 0-100] [--brightness 0-100] [--slot 0-3]`。
/// 颜色接受 `#RRGGBB` 或 `RRGGBB`(大小写不限),换算到 0–100% 通道。
/// 预设的颜色数规则在 [`build_led_request`] 里按
/// [`LedMode::color_count_range`] 校验,让用户在发帧之前看到人话错误。
pub fn parse_led_args(args: &[String]) -> Result<LedRequest, String> {
    let mut positional: Vec<&str> = Vec::new();
    let mut speed = DEFAULT_SPEED;
    let mut brightness = DEFAULT_BRIGHTNESS;
    let mut slot: u8 = 0;

    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let name = arg.as_str();
        if matches!(name, "--speed" | "--brightness" | "--slot") {
            // 选项值取下一个参数;缺值直接报人话错误
            let value = iter
                .next()
                .map(String::as_str)
                .ok_or_else(|| format!("选项 {name} 缺少参数值"))?;
            match name {
                "--speed" => speed = parse_in_range(value, 0, 100, "speed")? as u8,
                "--brightness" => brightness = parse_in_range(value, 0, 100, "brightness")? as u8,
                _ => slot = parse_in_range(value, 0, LED_SLOT_MAX as i64, "配置槽")? as u8,
            }
            continue;
        }
        if name.starts_with("--") {
            return Err(format!("未知选项:{name}(见 lfd-stationctl led --help)"));
        }
        positional.push(name);
    }

    let preset = positional
        .first()
        .copied()
        .ok_or("缺少预设(on/breath/gradient/rainbow/off/default)")?;

    build_led_request(preset, &positional[1..], speed, brightness, slot)
}

/// 解析一个 0..=max 的整数选项值。
fn parse_in_range(text: &str, min: i64, max: i64, field: &str) -> Result<i64, String> {
    let value: i64 = text
        .parse()
        .map_err(|_| format!("{field} 需要整数,实际 {text:?}"))?;
    if value < min || value > max {
        return Err(format!("{field} 必须在 {min}–{max},实际 {value}"));
    }
    Ok(value)
}

/// `lfd-stationctl led` 的帮助文案。
///
/// 断电语义必须写清:写入立即生效(DInput 通道),但断电重启后丢失;
/// 断电保持需要"保存到 flash"(`05 50 03`),该命令由 config save
/// 子命令提供(工单 12)。Flow/Feedback 不提供——见 docs/verified.md
/// 的待定清单。
pub fn led_usage() -> String {
    "用法:lfd-stationctl led <预设> [颜色…] [--speed 0-100] [--brightness 0-100] [--slot 0-3]

预设:
  on <#RRGGBB>                 常色恒亮(1 个颜色)
  breath <#RRGGBB> [颜色…]      呼吸(1–5 色,交替明暗)
  gradient <#RRGGBB> <颜色…>    渐变(2–5 色;多色即彩虹效果)
  rainbow                      渐变 5 色糖(红黄绿青蓝)
  off                          关灯
  default                      出厂灯效(蓝红绿循环)

选项:
  --speed <0-100>              循环速度(默认 50)
  --brightness <0-100>         亮度(默认 50)
  --slot <0-3>                 配置槽,LED 配置随槽存储(默认 0)

颜色形态 #RRGGBB(如 #ff0033),写入后立即生效。
断电语义:本次写入断电重启后会丢失;需要断电保持请随后执行
\"保存到 flash\"(05 50 03):lfd-stationctl config save --yes(二次确认)。"
        .to_string()
}
