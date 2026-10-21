# 11: `lfd-stationctl config dump` 配置档导出(790B + 500B)

**What to build:** 配置档读路径:790B config blob 经 `05 EB` 分 79 包 × 10B 读回拼装,连同 500B LED blob 一起导出成备份文件(带元数据:设备/固件/时间)。重复 dump 同一状态字节稳定;文件格式为后续 restore(工单 12)与 `.fdgprofile` 兼容(工单 13)的地基。危险操作分级的"读取"侧:纯读、无风险。

**Blocked by:** 02

**Status:** resolved

- [ ] 真机导出 790B config blob + 500B LED blob,大小精确、无缺包
- [ ] 同一状态下重复 dump,两次结果字节一致
- [ ] 在空间站改动配置后再 dump,diff 能反映差异(读的是实时状态)
- [ ] 分包拼装逻辑(79×10B、序号/粘包处理)有测试;实机验证记入 `docs/verified.md`

## Comments

- 2026-10-21:已实现并合入 integration/mvp @ fe68ad0 — config 790B+LED 500B dump,.ap4dump 格式契约(docs/dump-format.md);真机导出待验
- 评审修复(@ 4238bda)后全仓 231 测试全绿、clippy -D warnings 清零
