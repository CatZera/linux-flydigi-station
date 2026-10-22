# 03: 守护进程上传编排(XInput 切换 + usbfs + 状态机 + 回退)

**What to build:** lfd-stationd 编排:05 ED 切 XInput → 等 045e:028e 重枚举 → usbfs detach xpad/interface 0(从 switch-to-dinput.py 提取封装)→ 逐帧上传(ret=1 重发、超时上抛)→ A5 17 回 DInput → 中继自恢复。socket 进度事件(帧 x/N 包 y/985)。**守卫测试:任何路径不得发 DInput 版 start(05 A5 D0)**;中途失败安全退回(DInput 命令通道在,发 A5 17;失败则提示拔插)。

**Blocked by:** 01, 02, M4-3 工单01(daemon socket)

**Status:** resolved

- [ ] 假 usbfs 传输注入:全序列/ret=1 重发/中途失败退回
- [ ] DInput-start 禁令守卫测试
- [ ] 切换→重枚举→上传→回切 中继暂停/恢复接线
- [ ] 三关全绿;实机项(真壁纸、断电语义)记 verified.md

## Comments

- 2026-10-22:实现合入 9631df0(70 套件)。状态机/退回/砖路守卫/锁一拍纪律详见提交;socket lcd_upload/lcd_status 就绪,U1-U5 待验登记。
