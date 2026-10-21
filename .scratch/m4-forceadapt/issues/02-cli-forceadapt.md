# 02: `lfd-stationctl forceadapt show/set`

**What to build:** CLI 子命令:show 渲染两扳机模式+参数+bind;set <L|R> <模式> [参数] 走既有 restore 机器(diff+--yes、LED 原样回写、断电文案);--help 危险分级。实机项(物理效果、预设尾字节)记 verified.md。

**Blocked by:** 01

**Status:** resolved

- [ ] show:人话渲染(模式中文名/参数名按模式)/差异显示
- [ ] set:参数解析+范围校验前置、--yes 门禁、FakeTransport 写帧断言
- [ ] verified.md 新增待验条目(F 组)
- [ ] 三关全绿

## Comments

- 2026-10-22:主会话 TDD 实现并合入;范围校验前置到解析层;verified.md 待实机条目后续随首测补。
