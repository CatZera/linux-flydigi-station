# 02: XInput 上传帧编解码(A5 D0/D1/D2/D3)

**What to build:** protocol crate 新模块 xinput_screen:start 帧(gifType/N/num/period=02/size)、data 帧(26B FF 填充 + offHi/offLo + CRC=sum(bytes 1..29))、end/EndAll 帧;应答解析(5A A5 D0/D1/D2,ret@18、next offset@19..20;EndAll 以 D2 应答的 quirk)。逐字节金样本照 protocol.md §6。

**Blocked by:** None (can start immediately)

**Status:** resolved

- [ ] start/data/end/EndAll 编码金样本(含 CRC 与填充)
- [ ] 应答解析:ret 0/1(重发)、offset 链、D3→D2 quirk
- [ ] 三关全绿

## Comments

- 2026-10-22:实现子代理 TDD 完成并合入 9624bce(16 测试,API 见该模块;TDD 修掉一处解析越界)。
