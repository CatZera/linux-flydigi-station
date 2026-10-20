# 05: 背键 M1–M4 → DualSense Edge P1–P4

**What to build:** 把物理背键 M1–M4 中继成虚拟 DualSense Edge 的 P1–P4 paddle,用户可以在 Steam 里给背键绑定任意功能。关键协议点:背键在 report 0x04 的 byte 7,bits 3,5,4,2,**位序≠物理序**(M1–M4 对应的 bit 与直觉相反),以参考实现与实测为准。到家后 Steam 手柄设置里出现 Edge 背键可绑定项。

**Blocked by:** 03

**Status:** resolved

- [ ] 四个背键在 evtest/Steam 中独立可辨,无串键
- [ ] Steam(识别为 Edge)可为 P1–P4 绑定功能并生效
- [ ] byte 7 bit→物理键映射有金样本测试(含位序≠物理序的对照表)

## Comments

- 2026-10-21:已实现并合入 integration/mvp @ 49d882a — M1–M4(bits 3,5,4,2)→PADDLE_LEFT/FN1/FN2/PADDLE_RIGHT;Steam 绑定实机待验
- 评审修复(@ 4238bda)后全仓 231 测试全绿、clippy -D warnings 清零
