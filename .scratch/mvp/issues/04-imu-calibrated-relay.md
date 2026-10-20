# 04: IMU 校准中继(陀螺仪/加速度计入虚拟 DS)

**What to build:** 把 report 0x04 里的六轴 IMU(三轴陀螺仪 + 三轴加速度计)以正确校准值解码并映射进虚拟 DualSense 的陀螺仪/加速度计字段,Steam gyro-to-mouse 与原生支持 DS 的游戏里六轴可用。校准常数**逐字照抄** PROTOCOL.md:accel 792.2/803.5/792.2 LSB/g,offset −6.1/−98.0/+13.0;gyro pitch/yaw/roll = 0.377/0.400/0.114 deg/s/LSB;roll 符号未定,做成运行时配置项(默认按参考实现)。加一个"常数守卫"测试断言常数与 PROTOCOL.md 一致,防止后人顺手修改。

**Blocked by:** 03

**Status:** resolved

- [ ] Steam 中开启 gyro-to-mouse,转动手柄光标跟随;支持 DS 六轴的游戏内陀螺仪可用
- [ ] 校准常数与 PROTOCOL.md 逐字一致,且有守卫单元测试
- [ ] accel offset 应用正确(静止时读数接近 0/1g,方向正确)
- [ ] roll 符号为运行时配置项,默认值与参考实现一致
- [ ] IMU 解码有用真实记录报文做的金样本测试

## Comments

- 2026-10-21:已实现并合入 integration/mvp @ 51b69d4 — 校准常数照抄+守卫测试,raw→物理→DS 三段换算,roll 默认 −1 可配;Steam 陀螺仪实机待验
- 评审修复(@ 4238bda)后全仓 231 测试全绿、clippy -D warnings 清零
