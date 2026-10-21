# Spec: M4-3 本地 Web 面板 —— 状态、灯效、配置的浏览器入口

Status: ready-for-agent
来源:PROMPT.md v1.0 M4 清单("Web 面板(axum,只绑 127.0.0.1),体验类似 AriaNG")。

## Problem Statement

我是玩家,已有全套 CLI,但调灯效/看电量/切配置档时开终端敲命令不直观。我想要一个浏览器面板(像 AriaNG 之于 Aria2):打开 127.0.0.1 的页面就能看手柄状态、按按钮改灯效、备份恢复配置——而守护进程继续持有设备做中继,不被打断。

## Solution

两段式,daemon 为核:

1. **守护进程状态/命令接口**:lfd-stationd 增加一个 Unix socket(`$XDG_RUNTIME_DIR/lfd-station.sock`)。GET /status 返回 JSON(设备在位、连接方式、电量、固件、中继统计(报文率)、IMU 推流状态、版本);POST 命令子集:led 设置、rumble 一发、info 刷新。**命令经守护进程的设备句柄执行**(它持有 vendor 接口——不再要求停服务!这是对 CLI 仲裁模型的关键补强:CLI 仍直连独占,面板走 socket 共享 daemon 的属主)。
2. **Web 面板进程** `lfd-station-web`(独立 crate,axum):只绑 127.0.0.1:第三方端口默认 19830(可 --port/--addr 改,严禁 0.0.0.0);内嵌静态单页(无 CDN 依赖,离线可用)+ /api/* 代理到 daemon socket。systemd 用户服务可选(`lfd-stationctl install` 增加可选项)。

范围分期:第一期 = 只读状态页 + led 控制 + rumble 测试;config/宏/ForceAdapt 等写操作后续按 CLI 已有能力逐个暴露。

## User Stories

1. 作为玩家,启动面板服务后浏览器打开 127.0.0.1:19830,看到手柄在位/连接/电量/固件/中继报文率,自动刷新。
2. 作为玩家,页面点色轮/预设按钮改灯效,手柄灯立即变,**中继不被打断**(无需停服务)。
3. 作为玩家,页面按"测试震动"按钮,左右马达按给定强度震一下。
4. 作为玩家,手柄拔掉时页面显示"等待设备"而不是报错刷屏;插回自动恢复显示。
5. 作为用户,面板只监听 127.0.0.1,局域网访问不到(安全默认,--addr 明示才能改)。
6. 作为开发者,daemon socket 协议是版本化 JSON(v1 字段只增不删),面板与 daemon 可分别升级。

## Implementation Decisions

- daemon socket:`$XDG_RUNTIME_DIR/lfd-station.sock`(退化 /tmp/lfd-station-<uid>.sock,同仲裁锁的路径风格);一行请求一行响应(JSON);并发=单线程顺序处理(设备本来串行)。
- 命令执行模型:daemon 内部"命令通道"与"输入流读"分时复用同一 hidraw——现有 HidDevice 句柄 + 短暂互斥;命令期间中继输入丢弃(≤秒级,游戏无感,与 CLI 直连的取舍不同但要写进文档)。
- status 数据源:info 命令缓存(电量等低速字段,60s 或插拔事件刷新)+ 中继计数器(每秒报文数,已有循环里加计数)。
- web crate:axum + tokio;静态资源 include_str! 内嵌;无任何外部 CDN/字体依赖。
- CLI 新增:`lfd-stationctl status`(读同一 socket,终端一行版)。

## Testing Decisions

daemon socket:trait 注入假设备会话,金样本 JSON 断言(status 快照含/不含设备两态、led 命令帧字节、socket 读写往返)。web:/api 层用假 socket 客户端 trait 测试;绑定地址安全默认有测试(非 loopback 拒绝启动,除非 --addr 显式)。端到端(浏览器手动)记 verified.md。

## Out of Scope

- config/宏/ForceAdapt 的页面操作(第二期);每游戏配置档管理页;鉴权(仅 loopback,无密码——写进 README 安全说明);HTTPS;远程访问。

## Further Notes

AriaNG 的参照点:纯静态页 + 后端 API,页面无状态刷新。端口 19830 无特殊含义(可用即改)。
