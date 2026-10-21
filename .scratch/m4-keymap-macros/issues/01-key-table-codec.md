# 01: 键表区编解码(32 × target/turbo,identity/remap/macro/键鼠语义)

**What to build:** 790B config blob 键表区(13..108)的结构化视图:解析成领域类型(每键 target 语义 + turbo 设置)、编辑单键、序列化回 blob 且**其余字节逐字节保留**。含键 id↔人话名静态表。金样本:布局手工构造 + 真实出厂基线 blob(tests/fixtures 回归)。

**Blocked by:** None (can start immediately)

**Status:** resolved

- [ ] 解析 32 项:target(0xFF/自 id=identity、0x20=宏、0xFE=键鼠、其他=重映射)+ turboEnable(0/1/2)+ turboFreq
- [ ] 单键编辑(设/改/恢复 identity、turbo 三态)后序列化,除目标字节外 blob 不变(往返测试)
- [ ] 键 id↔名字表(A/B/X/Y/L1/R1/L2/R2/L3/R3/Start/Select/PS/上/下/左/右/M1..M6/C/Z/Fn/Turbo/Back,以 SS4 ControllerKey 0..31 为准,名字对不上的用 key<N>)
- [ ] 布局越界/畸形 target 的解析不 panic,返回结构化错误
- [ ] 真实基线 blob fixture 回归:解析成功、往返逐字节一致

## Comments

- 2026-10-22:实现子代理 TDD 完成并合入 fb687f3(16 测试;键名表取 SS4 ControllerKey 枚举;出厂基线 fixture 回归——顺带发现出厂档 C→L3、Z→R3、M1..M4→右/左/下/上、identity 行出厂写法 FF 01 00)。
