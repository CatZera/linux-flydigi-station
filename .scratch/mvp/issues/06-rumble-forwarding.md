# 06: 震动中继(游戏 rumble → 物理双马达)

**What to build:** 游戏/Steam 发给虚拟 DualSense 的输出报文里的双马达强度,被守护进程转发**一次**到物理手柄(`05 0F <L> <R>`);正确识别 Steam 的"停止报文"(无有效性标志 + 零电机)并转成停止。明确不做周期重发、不做 watchdog。效果:Proton/Steam 游戏内 rumble 生效,游戏退出/暂停后手柄不残留震动。

**Blocked by:** 03

**Status:** resolved

- [ ] Steam/游戏触发震动时物理手柄双马达按强度震动
- [ ] 游戏退出或发停止报文后马达停止,无残留震动
- [ ] 输出报文只转发一次:无周期重发逻辑、无 watchdog
- [ ] 停止报文识别(无有效性标志+零电机)有基于记录样本的测试

## Comments

- 2026-10-21:已实现并合入 integration/mvp @ 85b9c87 — DS 输出报文 rumble 解析+停止判据,只转发一次+同电平去重,无 watchdog;真机震动待验
- 评审修复(@ 4238bda)后全仓 231 测试全绿、clippy -D warnings 清零
