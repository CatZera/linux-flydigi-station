# 01: `lfd-stationctl mode` USB 模式切换命令

**What to build:** CLI 子命令 `lfd-stationctl mode`(显示当前模式:发现得到=DInput,045e:028e=XInput,都不在=不在位)与 `mode xinput`(DInput 通道发 05 ED,fire-and-forget,手柄会 USB 重枚举;提示"切回用 mode dinput 或插到装有本工具的机器")与 `mode dinput`(需当前为 XInput:经 usbfs 发 A5 17——复用 lfd-stationd 里 LCD 编排的 usbfs 模块 detach+claim+URB;切回 DInput 后守护进程自动接管)。帮助文本说明两模式差异(XInput=通用 Xbox 手柄无陀螺仪/背键/配置;DInput=本套件全功能,他机无软件不可见)。FakeTransport/假 usbfs 金样本;实机项(双向切换、跨机即插即用)记 verified.md。

**Blocked by:** None (can start immediately)

**Status:** resolved

- [ ] mode 无参显示当前模式(枚举 hidraw/sysfs 判断)
- [ ] mode xinput:05 ED 帧 + 重枚举提示
- [ ] mode dinput:usbfs A5 17(复用既有 usbfs 模块)+ 等待 04b4:2412 回归提示
- [ ] 帮助文本双模式语义;三关全绿;verified.md 登记

## Comments

- 2026-10-24 实机数据:用户确认手柄可**物理手动切换 USB 模式**(具体组合键待问,将补录)。即 mode 命令为便利品而非必需品;另注意 pad 插到其他机器/主机变化时模式行为由用户手动控制,无自动回退。godlike(另一台本机机)前面板 usb 8-2 口枚举失败 error -71(口的问题,与本仓无关)。

## Comments

- 2026-11-04:两段实现(8 片+续作接线收尾)合入 3d13be4;473 测试。M1/M2 实机待验。
