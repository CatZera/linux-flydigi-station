# 03: `lfd-stationctl keymap show/set` 与 `macro show/write`

**What to build:** CLI 子命令:keymap show(人话渲染当前槽键表)、keymap set <键> <目标> [--turbo …](diff + --yes 写入);macro show(时间线渲染)、macro write <JSON>(校验+diff+--yes)。全部复用既有 dump 读/restore 写机器与门禁文案(断电丢失提示、config 写=需确认)。实机验证项记 verified.md。

**Blocked by:** 01, 02

**Status:** resolved

- [ ] keymap show:32 键全表渲染(identity/remap 目标名/宏/键鼠 + turbo 状态)
- [ ] keymap set:单键重映射/恢复 identity/turbo 设置;未知键名与非法 target 前置报错
- [ ] macro show / macro write(JSON);--yes 门禁与既有 restore 语义一致(含 LED 原样回写)
- [ ] FakeTransport 测试:读脚本+写帧断言+门禁分支;--help 危险分级文案
- [ ] verified.md 补待验条目(改键游戏内生效、turbo 体感、宏出招——实机)

## Comments

- 2026-10-22:两段实现合入 91223d4(59 套件全绿)。keymap show/set 与 macro show/write 全语法见提交;M4-1 全部完成。
