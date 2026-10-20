# 13: `.fdgprofile` 格式兼容(加分项)

**What to build:** 导出的配置档与 mac 项目的 `.fdgprofile` 格式互认(逐字节布局见其 protocol.md §4),Linux 用户可以直接导入 Windows/mac 社区分享的配置文件。加分项,不阻塞 MVP 收尾(工单 14);若协议差异过大允许只做单向导入并在文档说明。

**Blocked by:** 11

**Status:** resolved

- [ ] 能解析真实 `.fdgprofile` 样本并按其布局解释字段
- [ ] dump 文件可转换为 `.fdgprofile`(或反向导入),关键字段映射正确
- [ ] 布局转换有金样本测试;限制/单向支持在 README 与帮助中说明

## Comments

- 2026-10-21:已实现并合入 integration/mvp @ a54482c — .fdgprofile 双向转换(790B/840B 按头互证);无灯效数据限制成文;社区样本对拍待验
- 评审修复(@ 4238bda)后全仓 231 测试全绿、clippy -D warnings 清零
