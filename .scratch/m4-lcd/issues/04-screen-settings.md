# 04: 屏幕设置 CLI(状态栏/屏幕睡眠)+ 面板卡片

**What to build:** `lfd-stationctl screen status-bar on|off` 与 `screen sleep [分钟]`(DInput 命令族 05 F2 02/03 等,读值语义按笔记);socket/web 面板补屏幕设置卡 + LCD 上传卡(文件选择/进度条/离线提示)。

**Blocked by:** 03(M4-4), M4-3 工单01/02

**Status:** ready-for-agent

- [ ] CLI 两命令(FakeTransport 金样本)
- [ ] socket/面板卡片(相位随 M4-3 面板结构)
- [ ] 三关全绿
