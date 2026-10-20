# apex4d

**Flydigi Apex 4(飞智八爪鱼4)Linux 统一支持套件** —— 输入增强 + 配置管理,一个 Rust 守护进程搞定:
把 Apex 4 的陀螺仪/背键/双马达震动中继成虚拟 DualSense Edge(Steam 按原生 PS5 手柄识别),
并提供灯效、震动测试、配置档备份恢复等配置能力,作为飞智空间站 + 驱动的 Linux 开源替代。

**Flydigi Apex 4 unified support suite for Linux** — a single Rust daemon that relays the pad's
gyro / back buttons / dual-motor rumble into a virtual DualSense Edge (native PS5 pad for Steam),
and manages LED effects, rumble tests and profile backup/restore — an open-source Linux
replacement for the Flydigi Space Station + driver.

状态:开发中(MVP = 中继 + 基础配置 + 配置档备份)。Status: work in progress.

- 需求 spec:`.scratch/mvp/spec.md`
- 实机验证记录:`docs/verified.md`(随开发建立)
- 配置档备份格式:`docs/dump-format.md`;`apex4ctl config import-fdg` / `export-fdg`
  与 mac/Windows 社区的 `.fdgprofile`(原始 config blob)互导,纯文件转换;
  限制:`.fdgprofile` 不含灯效数据,导入生成的备份档 LED 段为出厂默认渐变,
  且仅支持 Apex 4 的配置档(其他飞智型号未验证)
- 协议参考:Apex 4 报文/命令/校准常数均已在真实硬件上测得,详见仓库 `AGENTS.md` 指向的调研材料

License: MIT(移植参考代码的 attribution 见 `NOTICE`,随首个中继代码提交建立)。
