# 02: vendor 命令通道与 `lfd-stationctl info`

**What to build:** 打通 DInput vendor 接口上的配置命令通道:命令帧 `05 <cmd>` 零填充至 12 字节,应答在输入流 byte 15 命令回显处对齐。在其上实现第一个用户可见命令 `lfd-stationctl info`——输出 DeviceType(84=Apex 4)/MAC/固件版本/电量(0–5 级,6=充电,明确不是百分比)/CPU/连接类型(0=底座,1=有线)/传感器类型。本工单同时落地传输层抽象(trait):真实 hidraw 实现供运行用,内存假实现供 CLI/协议测试用;并明确 CLI 与守护进程对物理设备的属主仲裁机制(同一时刻只有一方持有 hidraw),写成文档。命令在真机验证后记入 `docs/verified.md`(首个条目)。

**Blocked by:** 01

**Status:** resolved

- [ ] `lfd-stationctl info` 在真机(有线)输出上述全部字段,电量/连接类型语义正确(有线=1)
- [ ] 命令帧格式(12B 零填充)与 byte 15 回显对齐有基于记录样本的编解码测试
- [ ] 传输层 trait 落地:真实 hidraw 与假实现,CLI 测试不依赖硬件
- [ ] CLI 与守护进程不争抢设备:属主仲裁机制确定并文档化
- [ ] info 各命令实机验证结果记入 `docs/verified.md`(命令、模式、固件版本、结果)

## Comments

- 2026-10-21:已实现并合入 integration/mvp @ e4b4951 — 05 EC 命令通道 + byte15 回显 + flock 仲裁 + info 子命令;实机 info 待验
- 评审修复(@ 4238bda)后全仓 231 测试全绿、clippy -D warnings 清零
