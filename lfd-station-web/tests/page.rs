//! 入口页接缝(M4-3 工单 02):内嵌单页的关键元素与安全约束。
//!
//! 页面是 `include_str!` 进二进制的单文件 HTML——断言只钉"契约面":
//! 标题、状态卡/灯效/震动三块的控件 id、轮询与 POST 的 API 路径、
//! 电量哨兵的人话映射,以及**无任何外链资源**(离线可用,不引 CDN)。
//! 布局与样式不在测试钉死范围(浏览器手动验收记 verified.md)。

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use tower::ServiceExt;

use lfd_station_web::server::{DaemonSocket, router};

/// 永远连不上的假 socket:页面测试不依赖 daemon 应答。
struct DownSocket;

impl DaemonSocket for DownSocket {
    fn round_trip(&self, _request: &str) -> Result<String, String> {
        Err("守护进程未运行".to_string())
    }
}

#[tokio::test]
async fn index_serves_the_panel_with_all_controls_inline() {
    let app = router(Arc::new(DownSocket));
    let response = app
        .oneshot(Request::builder().uri("/").body(Body::empty()).unwrap())
        .await
        .expect("oneshot 不失败");

    assert_eq!(response.status(), StatusCode::OK);
    let content_type = response
        .headers()
        .get("content-type")
        .unwrap()
        .to_str()
        .unwrap();
    assert!(content_type.starts_with("text/html"), "{content_type}");
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("页面体可读");
    let page = String::from_utf8(bytes.to_vec()).expect("页面是 UTF-8");

    // 标题
    assert!(page.contains("<title>"), "缺标题");

    // 状态卡:在位/连接/电量/固件/报文率/IMU + 人话总状态位
    for id in [
        "id=\"state\"",
        "id=\"device\"",
        "id=\"connection\"",
        "id=\"battery\"",
        "id=\"firmware\"",
        "id=\"relay-hz\"",
        "id=\"imu\"",
    ] {
        assert!(page.contains(id), "状态卡缺 {id}");
    }
    // 两句等待文案:daemon 不在/手柄不在都不是报错,是状态
    assert!(page.contains("等待守护进程"), "{page}");
    assert!(page.contains("等待设备"), "{page}");
    // 电量哨兵 6 的人话
    assert!(page.contains("充电"), "电量 6 哨兵要转人话");

    // "为什么不在位"(工单 03 W3):device_present=false 时状态卡不再只有
    // "等待设备"——mode 查询给出原因(XInput/上传中断/真不在)与一键切回
    assert!(page.contains("id=\"mode-reason\""), "状态卡缺原因行");
    assert!(
        page.contains("id=\"mode-switch-back\""),
        "状态卡缺一键切回按钮"
    );
    assert!(page.contains("切回 DInput"), "按钮文案要点明动作");
    assert!(page.contains("/api/mode"), "原因数据走 /api/mode");
    assert!(
        page.contains("/api/mode/dinput"),
        "一键切回走 /api/mode/dinput"
    );

    // 灯效控制:预设下拉(六个预设全在场)+ 颜色 + 滑条 + 应用
    for preset in ["on", "breath", "gradient", "rainbow", "off", "default"] {
        assert!(
            page.contains(&format!("value=\"{preset}\"")),
            "预设 {preset} 缺席"
        );
    }
    for id in [
        "id=\"led-preset\"",
        "id=\"led-color-1\"",
        "id=\"led-color-2\"",
        "id=\"led-speed\"",
        "id=\"led-brightness\"",
        "id=\"led-apply\"",
    ] {
        assert!(page.contains(id), "灯效控制缺 {id}");
    }

    // 震动测试:左右强度 + 时长 + 按钮
    for id in [
        "id=\"rumble-left\"",
        "id=\"rumble-right\"",
        "id=\"rumble-duration\"",
        "id=\"rumble-btn\"",
    ] {
        assert!(page.contains(id), "震动测试缺 {id}");
    }

    // LCD 卡(工单 04):原生文件选择 + 开始按钮 + 进度条 + 进度文本 +
    // 状态行(上传中手柄离线提示、needs_replug 的拔插提示都在文案里)
    for id in [
        "id=\"lcd-file\"",
        "id=\"lcd-start\"",
        "id=\"lcd-progress\"",
        "id=\"lcd-progress-text\"",
        "id=\"lcd-status\"",
    ] {
        assert!(page.contains(id), "LCD 卡缺 {id}");
    }
    assert!(page.contains("/api/lcd"), "LCD 上传走 /api/lcd");
    assert!(
        page.contains("/api/lcd_status"),
        "进度轮询走 /api/lcd_status"
    );
    assert!(page.contains("手柄暂时离线"), "上传中要提示手柄暂时离线");
    assert!(page.contains("拔插"), "needs_replug 要提示拔插恢复");

    // 屏幕设置卡(睡眠):与 CLI sleep 同一设置(U6 裁决)
    for id in ["id=\"sleep-minutes\"", "id=\"sleep-set\""] {
        assert!(page.contains(id), "屏幕设置卡缺 {id}");
    }
    assert!(page.contains("/api/sleep"));

    // 轮询与命令都走相对路径的 /api;2 秒节拍在场
    assert!(page.contains("/api/status"));
    assert!(page.contains("/api/led"));
    assert!(page.contains("/api/rumble"));
    assert!(page.contains("2000"), "2s 自动刷新");

    // 双摇杆同屏契约
    for id in [
        "id=\"stick-radar-L\"",
        "id=\"stick-radar-R\"",
        "id=\"stick-curve-L\"",
        "id=\"stick-curve-R\"",
    ] {
        assert!(page.contains(id), "双摇杆页缺 {id}");
    }

    // 反馈与社区页替换原「系统与边界」
    assert!(!page.contains("系统与边界"), "应已移除「系统与边界」文案");
    assert!(
        !page.contains("data-panel=\"system\""),
        "应已移除 data-panel=\"system\""
    );
    assert!(
        page.contains("data-panel=\"feedback\""),
        "缺 data-panel=\"feedback\""
    );
    assert!(page.contains("反馈与社区"), "缺「反馈与社区」导航/文案");
    assert!(page.contains("id=\"fb-copy-btn\""), "缺诊断报告复制按钮");
    assert!(
        page.contains("https://github.com/CatZera/linux-flydigi-station/issues"),
        "缺 GitHub Issues 引导链接"
    );

    // 离线资源守卫:禁止任何外部资源加载,仅允许本地 /assets/ 或 /favicon.ico 图标以及指向本仓库的 https:// 跳转链接
    assert!(!page.contains("http://"), "页面不许出现 http://");
    assert!(
        !page.contains("rel=\"stylesheet\"") && !page.contains("rel='stylesheet'"),
        "不许外链样式表"
    );
    for rest in page.split("<link").skip(1) {
        let tag = rest.split('>').next().unwrap_or("");
        let after_href = tag
            .split("href=")
            .nth(1)
            .unwrap_or_else(|| panic!("<link 缺 href: {tag}"));
        let trimmed = after_href.trim_start();
        let quote = trimmed
            .chars()
            .next()
            .filter(|c| *c == '"' || *c == '\'')
            .unwrap_or_else(|| panic!("<link href 需加引号: {tag}"));
        let href = trimmed[1..]
            .split(quote)
            .next()
            .unwrap_or("");
        assert!(
            href.starts_with("/assets/") || href == "/favicon.ico",
            "<link 仅允许本地离线图标资源,实际 href={href:?}"
        );
    }
    assert!(!page.contains("url(http"), "CSS 不许外链资源");
    assert!(!page.contains("@import"), "CSS 不许 @import");
    assert!(!page.contains("fetch(\"http"), "fetch 不许请求外部 URL");
    assert!(!page.contains("fetch('http"), "fetch 不许请求外部 URL");
    for rest in page.split("https://").skip(1) {
        assert!(
            rest.starts_with("github.com/CatZera/linux-flydigi-station"),
            "https:// 仅允许白名单仓库链接,实际 https://{rest:.60}"
        );
    }
    for rest in page.split("src=").skip(1) {
        let trimmed = rest.trim_start();
        let path = trimmed
            .strip_prefix('"')
            .or_else(|| trimmed.strip_prefix('\''))
            .unwrap_or(trimmed);
        assert!(
            path.starts_with("/assets/"),
            "src= 只允许引用本地 /assets/ 资源,实际 {path:.40}"
        );
    }
}

// ---------------------------------------------------------------------------
// 电量/连接的人话映射:JS 内嵌数据表与渲染函数难以直接调,但映射表以
// JSON 字面量形式内嵌,可整段取出断言(哨兵语义是协议契约)。
// ---------------------------------------------------------------------------

#[test]
fn battery_sentinel_and_connection_wording_are_built_in() {
    let page = lfd_station_web::page::INDEX_HTML;
    // 6 = 充电哨兵;0-5 = 等级。连接:0 = 底座,1 = 有线。
    assert!(page.contains("充电"));
    assert!(page.contains("底座"));
    assert!(page.contains("有线"));
}

#[tokio::test]
async fn favicon_and_app_icon_routes_serve_embedded_assets() {
    let app = router(Arc::new(DownSocket));

    let ico = app
        .clone()
        .oneshot(Request::builder().uri("/favicon.ico").body(Body::empty()).unwrap())
        .await
        .expect("favicon.ico oneshot 不失败");
    assert_eq!(ico.status(), StatusCode::OK);
    assert_eq!(ico.headers().get("content-type").unwrap(), "image/x-icon");

    let svg = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/assets/favicon.svg")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .expect("favicon.svg oneshot 不失败");
    assert_eq!(svg.status(), StatusCode::OK);
    assert_eq!(svg.headers().get("content-type").unwrap(), "image/svg+xml");
    let svg_bytes = axum::body::to_bytes(svg.into_body(), usize::MAX)
        .await
        .expect("favicon.svg 体可读");
    assert!(std::str::from_utf8(&svg_bytes).unwrap().contains("<svg"));

    let png = app
        .oneshot(
            Request::builder()
                .uri("/assets/icon-192.png")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .expect("icon-192.png oneshot 不失败");
    assert_eq!(png.status(), StatusCode::OK);
    assert_eq!(png.headers().get("content-type").unwrap(), "image/png");
    let png_bytes = axum::body::to_bytes(png.into_body(), usize::MAX)
        .await
        .expect("icon-192.png 体可读");
    assert!(png_bytes.starts_with(b"\x89PNG"));
}
