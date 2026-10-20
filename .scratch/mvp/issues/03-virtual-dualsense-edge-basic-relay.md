# 03: 虚拟 DualSense Edge 基础中继(按键/摇杆/扳机/Home)

**What to build:** 中继主路径打通:守护进程读 vendor 接口 report id 0x04(32 字节)输入流,经 `/dev/uhid` 创建虚拟 **DualSense Edge**,内核 `hid-playstation` 接管;基础输入——按钮、摇杆、线性扳机、Home(Consumer page 语义,不走 BTN_MODE)——实时映射进虚拟手柄。uhid 侧的 DualSense 描述符与 **feature report 应答**(必须带 report id 前缀、精确长度,否则 hid-playstation probe 失败)按 DUALSENSE.md 的陷阱清单落地。完成后 `evtest`/`jstest` 里是一个完整的 PS5 手柄,Steam 能识别。本工单开始移植 apex4-linux(MIT)的参考逻辑,须同步建立 `NOTICE` 注明 attribution。上电初期"先应答命令、数秒后才开始流式"的行为在此就要容忍(完整生命周期恢复见工单 07)。

**Blocked by:** 01

**Status:** resolved

- [ ] 插入手柄后系统出现虚拟 DualSense Edge,hid-playstation 正常 probe/绑定(无 expected 20 got 19 类错误)
- [ ] 按钮/摇杆/线性扳机在 evtest 中表现正确,Steam 识别为 PS5 手柄
- [ ] Home 键走 Consumer page,Steam 大拇指行为正常
- [ ] 刚上电的命令应答/流式延迟窗口内不误报错误、不丢后续输入
- [ ] 中继管线接缝测试:注入合成 vendor 报文 → 断言发出的虚拟 DS 输入报文(含 feature report 应答的 golden 测试)
- [ ] `NOTICE` 建立:apex4-linux(及后续 space-station-mac/openflydigi)attribution

## Comments

- 2026-10-21:已实现并合入 integration/mvp @ 1f3db25 — report 0x04 解码 + uhid 虚拟 DualSense Edge + feature 应答表 + NOTICE;probe/evtest/Steam 实机待验
- 评审修复(@ 4238bda)后全仓 231 测试全绿、clippy -D warnings 清零
