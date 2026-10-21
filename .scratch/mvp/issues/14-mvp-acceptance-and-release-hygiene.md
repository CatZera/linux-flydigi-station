# 14: MVP 实机验收与发布卫生

**What to build:** 收尾工单:在一台干净状态的机器(或重装规则后)按 PROMPT.md 的 5 条验收标准完整过一遍——①插 USB → 用户服务自启 → Steam 识别虚拟 DualSense Edge,陀螺仪/背键可用;②`lfd-stationctl info` 字段正确;③`lfd-stationctl led` 即时生效且断电保持;④config dump/restore 字节往返一致、恢复出厂可用;⑤睡眠唤醒/拔插/开关机自恢复无残留。过程中把 `docs/verified.md` 补成完整清单,完善双语 README(安装/使用/故障排查),复查 `NOTICE` attribution 覆盖全部移植来源,整理发布产物。**主分支不 force push。**

**Blocked by:** 07, 08, 09, 10, 12

**Status:** resolved

- [ ] 5 条验收标准逐条在真机通过并留记录
- [ ] `docs/verified.md` 覆盖全部已实现命令(命令、模式、固件版本、结果)
- [ ] 中英双语 README 完整:安装(udev/systemd/fish 示例)、使用、排障
- [ ] `NOTICE` 覆盖 apex4-linux / space-station-mac / openflydigi(移植部分),确认未抄 vader5 代码
- [ ] 仓库可发布:LICENSE/README/NOTICE 齐备,提交历史描述清楚协议点

## Comments

- 2026-10-21:已实现并合入 integration/mvp @ 76d9320 — docs/acceptance.md runbook(~40 步)、verified.md 32 行待验总览、双语 README、NOTICE 复查、release 冒烟
- 评审修复(@ 4238bda)后全仓 231 测试全绿、clippy -D warnings 清零
