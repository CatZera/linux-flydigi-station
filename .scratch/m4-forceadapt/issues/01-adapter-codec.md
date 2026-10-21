# 01: TriggerAdapter 编解码(20B 块、六模式、菜单预设、范围校验)

**What to build:** lfd-station-protocol 新模块 forceadapt:L/R 扳机 adapter 块(185/205 起 20B)的结构化视图(mode/bind/params)、六模式菜单预设构造器(实测字节,尾 4B 填 0 标注待补)、按 UI 范围的 set 请求校验、写回保留其余字节。

**Blocked by:** None (can start immediately)

**Status:** resolved

- [ ] from_blob/write_into + 不编辑往返字节不变;单侧编辑只动该侧 20B
- [ ] 六模式菜单预设金样本(文档实测 bytes 0..16 逐字)
- [ ] set 请求按模式校验参数范围(越界人话错误)
- [ ] 未知 type(>5)解析返回错误不 panic
- [ ] 三关全绿(test/fmt/clippy)

## Comments

- 2026-10-22:主会话 TDD 实现并合入(TriggerAdapter 20B 视图/六模式预设/范围校验);发现并钉死 250 vs 255 文档矛盾;尾 4 字节未实测填 0 待实机补全。
