# 01: 槽位标题编解码 + 切换/查询帧

**What to build:** protocol crate 新模块 profile:标题(770..789,UTF-16LE,≤10 码元,持整份 blob、往返保留)读写;切换帧 `05 50 05 <slot>`(ack 回显 50);当前槽查询 `05 EB A0`(r[3]=slot,游标 caveat 成文)。金样本 + FakeTransport 层帧断言留给 CLI 工单。

**Blocked by:** None (can start immediately)

**Status:** resolved

- [ ] 标题 UTF-16LE 编解码(ASCII/中文/截断)金样本;往返逐字节保留
- [ ] 切换帧编码 + ack 判别;查询帧解析(r[3]=slot)
- [ ] 槽号 0–7 校验;游标语义 caveat 文档化
- [ ] 三关全绿

## Comments

- 2026-10-22:两段实现(首代理 5 提交+续作补 decode 截断边界)合入 b159226;334 测试;API 见 profile 模块。
