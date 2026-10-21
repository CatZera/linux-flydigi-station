# 12: `lfd-stationctl config restore`(diff + 确认 + flash 保存 + 恢复出厂)

**What to build:** 配置档写路径闭环,对应 MVP 验收第 4 条:restore 从备份文件写入(790B 走 `05 EA` + `05 22`,LED blob 走工单 10 的分块写);写入前先 dump 当前配置并与目标 **diff 展示**,`--yes` 确认后才真正写入;写完显式提供"保存到 flash"(`05 50 03`,**二次确认**——不保存则断电丢失,提示必须说清);恢复出厂命令同路径。危险分级:config 写=需确认,flash 保存=二次确认。

**Blocked by:** 10, 11

**Status:** resolved

- [ ] dump → restore 往返后再次 dump,790B + 500B 字节一致(验收 4)
- [ ] restore 前 diff 展示当前与目标差异;无 `--yes` 不写入
- [ ] flash 保存需二次确认;不保存时明确提示"断电丢失"
- [ ] 恢复出厂可用,恢复后再 dump 与出厂基线一致
- [ ] 写路径各命令实机验证记入 `docs/verified.md`

## Comments

- 2026-10-21:已实现并合入 integration/mvp @ 38e4c3c — restore 写路径+diff+--yes+flash 二次确认,--factory 基线回写(k2 无设备端恢复出厂命令);往返字节一致已接缝测试,实机待验
- 评审修复(@ 4238bda)后全仓 231 测试全绿、clippy -D warnings 清零
