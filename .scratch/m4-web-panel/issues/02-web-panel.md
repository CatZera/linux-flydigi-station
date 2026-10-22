# 02: lfd-station-web 面板(axum,内嵌单页)

**What to build:** 独立 crate:axum 只绑 127.0.0.1:19830(--addr/--port 可改,非 loopback 需显式);/api/status、/api/led、/api/rumble 代理 daemon socket;内嵌无 CDN 依赖的状态单页(自动刷新、色轮/预设改灯、震动按钮);`lfd-stationctl status` 终端一行版同协议。

**Blocked by:** 01

**Status:** resolved

- [ ] 非 loopback 默认拒绝启动的安全测试
- [ ] /api 假 socket 客户端测试(两态/命令透传/daemon 不在时人话错误)
- [ ] 单页:状态卡(在位/电量/固件/报文率)、灯效控制、震动测试;无外链资源
- [ ] README 安装节补面板;三关全绿

## Comments

- 2026-10-22:实现合入 6bf83ca(417 测试)。lfd-station-web 127.0.0.1:19830,状态/灯效/震动三卡;lfd-stationctl status 同协议。M4-3 第一期完成。
