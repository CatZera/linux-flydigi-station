# 02: 宏区编解码(count/偏移表/动作序列)+ JSON 宏文件

**What to build:** 790B config blob 宏区(230..767)的结构化视图:解析 count+偏移表+逐宏 {key, actionCount LE16, enable, N×(t×10ms 累计, key, event)};从 JSON 文件构建宏并写入宏区;上限校验(宏数 ≤5、每宏 ≤64 步、区域不溢出);序列化保留其余字节。金样本含文档实测的"M1 上 4 步宏"形态。

**Blocked by:** 01

**Status:** resolved

- [ ] 解析现有宏区为人话结构(绑定键/使能 once|press|click/动作序列时间线)
- [ ] JSON 宏文件(版本字段/键名/使能/动作数组)严格解析:坏文件人话报错不发帧
- [ ] 构建+写入:新宏进宏区、偏移表重算、count 更新;越界(>5 宏/64 步/空间不足)前置拒绝
- [ ] 往返:不编辑序列化 == 原字节;写一个宏后仅宏区变化
- [ ] 时间语义:动作 t 为累计 ×10ms,JSON 用毫秒换算

## Comments

- 2026-10-22:实现子代理 TDD 完成并合入 e0cbd5d(28 测试;JSON 形态定稿见 macros.rs 模块文档;TDD 抓出 count 越界与 t 增量/绝对时间两 bug)。
