//! led 共享构造接缝(M4-3):守护进程 socket 命令与 CLI 参数解析共用
//! "预设/颜色/速度/亮度/槽 → LedRequest" 的构造规则。规则本体(颜色数、
//! 预设映射)在工单 10 的 CLI 测试里已有全套钉子,这里钉共享入口的
//! 行为与错误文案,供 socket 侧 JSON 请求复用。

use lfd_station_protocol::led::{LedMode, Rgb};
use lfd_station_device::led::{LED_SLOT_MAX, build_led_request};

#[test]
fn builds_each_preset_with_its_colour_rules() {
    // on:1 色
    let request = build_led_request("on", &["#ff0000"], 50, 50, 0).unwrap();
    assert_eq!(request.effect.mode, LedMode::On);
    assert_eq!(request.effect.colors, vec![Rgb::from_percent(100, 0, 0)]);
    assert_eq!(request.slot, 0);

    // gradient:2–5 色,不带 # 的写法
    let request =
        build_led_request("gradient", &["ff0000", "00ff00", "0000ff"], 50, 50, 0).unwrap();
    assert_eq!(request.effect.mode, LedMode::Gradient);
    assert_eq!(request.effect.colors.len(), 3);

    // rainbow:渐变 5 色糖
    let request = build_led_request("rainbow", &[], 30, 80, 2).unwrap();
    assert_eq!(request.effect.mode, LedMode::Gradient);
    assert_eq!(request.effect.colors.len(), 5);
    assert_eq!(request.slot, 2);

    // off / default:不带颜色
    assert_eq!(
        build_led_request("off", &[], 50, 50, 0)
            .unwrap()
            .effect
            .mode,
        LedMode::Close
    );
    assert_eq!(
        build_led_request("default", &[], 50, 50, 0)
            .unwrap()
            .effect
            .mode,
        LedMode::Default
    );
}

#[test]
fn rejects_bad_requests_with_the_same_messages_as_the_cli() {
    let cases: &[(&str, &[&str], &str)] = &[
        ("disco", &[], "未知预设"),
        ("on", &[], "on 需要 1 个颜色"),
        ("on", &["#ff0000", "#00ff00"], "需要 1 个颜色"),
        ("on", &["zzzzzz"], "颜色"),
        ("on", &["ff00"], "颜色"),
        ("gradient", &["#ff0000"], "gradient 需要 2–5 个颜色"),
        ("off", &["#ff0000"], "off 不接受颜色"),
        ("rainbow", &["#ff0000"], "rainbow 不接受颜色参数"),
    ];
    for (preset, colors, expected_fragment) in cases {
        let err = build_led_request(preset, colors, 50, 50, 0)
            .expect_err(&format!("{preset} {colors:?} 必须被拒绝"));
        assert!(
            err.contains(expected_fragment),
            "{preset} {colors:?} 的报错 {err:?} 应包含 {expected_fragment:?}"
        );
    }
}

#[test]
fn slot_range_is_validated_by_run_led_not_the_builder() {
    // 构造器不做槽校验(执行器 run_led 兜底);越界也能构造,错误留到执行
    let request = build_led_request("off", &[], 50, 50, LED_SLOT_MAX + 1).unwrap();
    assert_eq!(request.slot, LED_SLOT_MAX + 1);
}
