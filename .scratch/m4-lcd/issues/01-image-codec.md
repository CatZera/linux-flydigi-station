# 01: 图像转换 crate(PNG/GIF → LVGL bin 帧)

**What to build:** 新 crate lfd-station-screen:任意图片解码/缩放到 160×80 → 单帧 LVGL bin(4B 头 LE `04 80 02 0A` + RGB565 **大端** + 量化 R/8+0.5 G/4+0.5 B/8+0.5);GIF → ≤35 帧序列(超限前置拒绝),帧延时 ms 取 GIF centisecond×10;输出 (frames: Vec<[u8;25604]>, delays_ms)。金样本:头/量化边界(0,127,128,255)/大端/延时。

**Blocked by:** None (can start immediately)

**Status:** resolved

- [ ] 静态图(任意尺寸,letterbox 或拉伸,选定一种并成文)→ 单帧 bin 逐字节金样本
- [ ] 量化边界 0/127/128/255 → 5/6/5 位精确值;RGB565 大端
- [ ] GIF 多帧:延时、>35 帧拒绝、帧数上限常量
- [ ] 依赖仅 image crate;三关全绿

## Comments

- 2026-10-22:实现子代理 TDD 完成并合入 94f933a(9 测试;API:convert()->Animation{frames,delays_ms},FRAME_LEN 25604,MAX_FRAMES 35;策略=拉伸)。
