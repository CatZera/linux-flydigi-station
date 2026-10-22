# 02: `config title/list/use` CLI

**What to build:** lfd-stationctl:config title get [槽] / set <槽> <名>(diff+--yes,断电文案);config use <slot>(切换,提示灯效映射立即跟随);config list(8 槽标题+激活标记,读序避坑)。FakeTransport 金样本;实机项记 verified.md。

**Blocked by:** 01,且避开工单 03(keymap/macro CLI)并行期

**Status:** resolved

- [ ] 三个子命令 + --help 危险分级
- [ ] config list 读序(先 config 后 LED、逐槽)避坑测试
- [ ] 三关全绿

## Comments

- 2026-10-22:实现合入 1d08f3d(68 套件全绿)。title/use/list 三命令;切换不需 save(文档裁决);P1-P4 实机待验已登记。
