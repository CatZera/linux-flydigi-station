# Spec: lfd-stationd MVP —— Flydigi Apex 4 Linux 统一支持套件(中继 + 基础配置 + 配置档备份)

Status: resolved
来源:2026-10-20 需求访谈定稿 PROMPT.md v1.0(调研已完成、需求已与设备主人确认,本 spec 为其结构化转写,决策不再重议)。

## Problem Statement

我是 Flydigi Apex 4(飞智八爪鱼4)手柄的用户,主力机是 Arch Linux,主要在 Steam(Proton / Steam Input 链路)玩游戏。这台手柄在 Linux 上处于"半残"状态:官方飞智空间站只有 Windows 版;插上 Linux 后它只是一个普通手柄——陀螺仪用不了(Steam 里根本没有六轴输入)、背键 M1–M4 系统和游戏都不认识、RGB 灯效和配置档(含 ForceAdapt、按键映射等在空间站里配好的东西)没有任何工具可以查看/备份/修改,官方也不会提供。我想要一个开源的 Linux 替代品:插上就能用全部输入能力,并且能管理配置——而不是在两个互不相干的工具之间来回切换。

## Solution

一个 Rust workspace、两个发布物:

- **`lfd-stationd` 守护进程**:物理手柄常驻 DInput 模式,守护进程通过 hidraw 上的 vendor 接口读 1000 Hz 输入流(陀螺仪/加速度计、背键、线性扳机、摇杆),经 `/dev/uhid` 生成一个虚拟 **DualSense Edge**;内核 `hid-playstation` 接管后,Steam/游戏把它当原生 PS5 手柄(背键即 Edge P1–P4,Steam 可绑定,陀螺仪直接可用)。游戏的震动输出报文被转发回物理手柄的双马达。默认通过 SDL 隐身 hint 让游戏只看到虚拟手柄,配套 systemd 用户服务,插上 USB 即自动工作。
- **`lfd-stationctl` CLI**:对同一 vendor 命令通道做配置管理——设备信息/电量、震动测试、灯效、睡眠时间;配置档(config blob + LED blob)整读整写的备份/恢复/恢复出厂。

MVP 验收(实机):USB 有线插入 → 用户服务自启 → Steam 识别虚拟 DualSense Edge 且陀螺仪、背键可用;`lfd-stationctl info`/`led`/`config dump/restore` 全部正确;断电、拔插、睡眠唤醒后守护进程自恢复且无残留震动。

## User Stories

连接与生命周期

1. 作为玩家,我把手柄用 USB-C 线插上电脑,lfd-stationd 用户服务自动启动并开始工作,这样我不需要每次手动跑命令。
2. 作为玩家,我用 2.4G 底座连接手柄,守护进程同样能发现并中继,这样我不被线缆绑住(底座与有线同为 `04b4:2412`,产品字符串不同,识别不能靠名字)。
3. 作为普通用户(非 root),udev 规则授权我对 hidraw 和 `/dev/uhid` 的读写,守护进程以用户身份运行,这样我不需要给游戏设备提权。
4. 作为玩家,我拔插手柄、让电脑睡眠再唤醒、或对手柄开关机,守护进程自动重新发现并恢复中继,不留下残留震动或失效的虚拟手柄。
5. 作为用户,手柄不在时守护进程安静等待(发现逻辑幂等),插上后自动接入,这样服务可以常驻不自崩。
6. 作为用户,手柄刚上电时先应答命令、数秒后才开始流式输入,守护进程容忍这个窗口,不会误判设备故障。

输入中继

7. 作为 Steam 玩家,虚拟手柄被识别为 DualSense Edge,这样 Steam 按原生 PS5 手柄对待它(不需要 Steam Input 转译层兜底)。
8. 作为玩家,我想要六轴 IMU(三轴陀螺仪 + 三轴加速度计)以正确校准值中继,这样 Steam 的 gyro-to-mouse 和原生支持 DualSense 的游戏里陀螺仪可用。
9. 作为背键用户,我想要 M1–M4 映射为 DualSense Edge 的 P1–P4 paddle,这样我可以在 Steam 里给背键绑定任意功能(注意物理序与 bit 序不同)。
10. 作为玩家,我想要摇杆和线性扳机按原始精度中继,这样手感与原生 DualSense 一致。
11. 作为玩家,游戏里的震动(DualSense 输出报文)被转发到物理手柄双马达,这样 Proton/Steam 的 rumble 生效。
12. 作为玩家,Steam 发出的"停止震动"报文能被正确识别并转发成停止,这样游戏退出/暂停后手柄不会一直震。
13. 作为玩家,物理手柄默认对 SDL 游戏隐身(environment.d 写 ignore hint,SDL2/SDL3 两种拼写都覆盖),这样游戏不会收到双重输入。
14. 作为玩家,我可以用 `--no-hide` 关闭隐身(比如要调试物理手柄本身),这样隐身不是黑箱。
15. 作为 Home 键用户,Home 按键走 Consumer page 语义中继,这样 Steam 大拇指模式等行为正常。

配置管理(CLI)

16. 作为用户,我运行 `lfd-stationctl info`,能看到型号(DeviceType 84 = Apex 4)、MAC、固件版本、电量、CPU、连接类型(0=底座,1=有线)、传感器类型,这样我不需要装空间站就能了解设备状态。
17. 作为用户,电量显示为 0–5 级(6=充电中)而非百分比,与设备真实语义一致,这样我不会误读电量。
18. 作为用户,我运行震动测试命令,左右马达按指定强度震动一下,这样我能快速确认链路和马达健康。
19. 作为用户,我运行 `lfd-stationctl led ...` 设置灯效,灯效立即生效,手柄断电重启后仍保持,这样灯效设置是持久的。
20. 作为用户,我能查询和设置手柄自动睡眠时间,这样我可以按自己的习惯省电或防休眠。
21. 作为用户,我运行 `lfd-stationctl config dump` 把 790B config blob + 500B LED blob 完整导出成文件,这样我在空间站(或别人)配好的配置可以存档。
22. 作为用户,我运行 `lfd-stationctl config restore <file>`,写入前先看到与当前配置的 diff,`--yes` 确认后才真正写入,这样我不会盲目覆盖精心调好的配置。
23. 作为用户,恢复配置后我可以显式执行"保存到 flash"(`05 50 03`),并得到二次确认提示,这样我知道断电是否保留。
24. 作为用户,我能恢复出厂设置,这样折腾坏了有退路。
25. 作为用户,`config dump`/`restore` 往返字节一致(790B+500B 无损),这样备份是可信的。
26. 作为加分项,导出的配置档格式兼容 mac 项目的 `.fdgprofile`,这样我可以与 Windows/mac 用户交换配置。

运维与开源

27. 作为 Arch 用户,udev 规则 + systemd 用户服务随包安装,一次装好永久生效,这样升级软件不破坏授权。
28. 作为贡献者,项目以 MIT 发布并带 NOTICE 注明移植来源(apex4-linux、space-station-mac、openflydigi,均 MIT;vader5 为 GPL-2.0 只参考架构不抄代码),这样法律上干净、上游可追溯。
29. 作为中英文用户,我想要双语 README,这样不同语言的用户都能上手。
30. 作为维护者,每条协议命令实机验证后记入 `docs/verified.md`(命令、模式、固件版本、结果),这样后续改动有据可查。
31. 作为用户,`lfd-stationctl --help` 的子命令/参数自解释,危险操作(写入/flash 保存)在帮助与执行时都有明确分级提示,这样我敢放心用。
32. 作为开发者,我要的是单一守护进程整合输入与配置(不是两个独立工具),这样部署、发现、生命周期管理只有一套。

## Implementation Decisions

总体架构

- Rust workspace,两个成员 crate:`lfd-stationd`(守护进程)与 `lfd-stationctl`(CLI)。共享一个协议 crate(编码/解码/校准),守护进程与 CLI 都建立在它之上;CLI 通过守护进程或直连设备执行命令,以实现简单为准,但物理设备同一时刻只能有一个属主,命令通道需要仲裁(守护进程持有设备时 CLI 不应争抢 hidraw)。
- CLI 先行;本地 Web 面板(axum,只绑 127.0.0.1)为后续迭代,不在本 spec。
- 阶段划分 M0 骨架 → M1 中继 → M2 基础配置 → M3 配置档备份;每个命令实机验证后记入 `docs/verified.md`。

设备发现与授权

- 物理手柄常驻 **DInput 模式**(`04b4:2412`,四接口同 ID):vendor 接口同时承载配置命令与 IMU 输入流,用户态 hidraw 可读写;游戏输入全部走虚拟 DualSense。XInput 模式(`045e:028e`)实测单接口被内核 xpad 独占,仅未来 LCD 上传需要,不用于 MVP。
- 设备发现:**遍历 hidraw,以报表描述符前缀 `06 a0 ff` 定位 vendor 接口**。不能靠 VID:PID(四接口同 ID),不能靠产品字符串(有线 "Flydigi APEX 4" 与底座 "Flydigi VADER3" 字符串不同)。
- udev 规则文件名编号 **< 73**(如 `72-lfd-stationd.rules`):`uaccess` tag 由 systemd `73-seat-late.rules` 消费,`99-` 会晚于它失效;规则需覆盖 hidraw 读写与 `/dev/uhid`。
- 有线 vendor 流约 500 Hz、底座 1000 Hz;发现与中继逻辑不假设固定速率。

输入中继(M1,参考实现逐行对照移植)

- 读 DInput vendor 接口 **report id 0x04(32 字节)**:IMU 三轴陀螺仪/加速度计、背键 M1–M4(byte 7 的 bits 3,5,4,2,位序≠物理序)、Home(Consumer page,不走 BTN_MODE)、线性扳机、摇杆。
- 经 `/dev/uhid` 生成虚拟 **DualSense Edge**,由内核 `hid-playstation` 接管;背键=Edge P1–P4。
- 校准常数**直接照抄** apex4-linux 的 PROTOCOL.md:accel 792.2/803.5/792.2 LSB/g,offset −6.1/−98.0/+13.0;gyro pitch/yaw/roll = 0.377/0.400/0.114 deg/s/LSB;roll 符号未定,留运行时配置项。不得自行发明/拟合常数。
- rumble:虚拟 DS 的输出报文转发一次到物理手柄(`05 0F <L> <R>`);正确识别 Steam 的"停止报文"(无有效性标志 + 零电机);**不做周期重发、不做 watchdog**。
- uhid feature report 应答:hid-playstation probe 时必须**带 report id 前缀、精确长度**,否则 probe 失败(expected 20 got 19 类错误)。
- 隐身:默认写 environment.d 的 SDL ignore hint(SDL2/SDL3 两种拼写),配套 systemd 用户服务;`--no-hide` 可关。
- 已知设备行为需容忍:刚上电先应答命令、数秒后才开始流式;睡眠唤醒/开关机后自恢复(apex4-linux 已验证可行)。拔插/开关机循环后不得有残留震动。

配置通道与命令(M2/M3,DInput 通道)

- 命令帧格式:`05 <cmd>` + 零填充至 12 字节;应答在输入流 byte 15 命令回显处对齐。
- `lfd-stationctl info`:DeviceType(84=Apex 4)/MAC/固件/电量 0–5 级(6=充电,不是百分比)/CPU/连接类型(0=底座,1=有线)/传感器类型。
- 震动测试、灯效、睡眠时间命令。
- 灯效:500B LED blob,分块写 `05 E7` + `05 33`;ack 索引 1-based,头包 ack=0xFF。
- 配置档:790B config blob,读 = `05 EB`(79 包 × 10B),写 = `05 EA` + `05 22`;写后须 `05 50 03` 保存到 flash,否则断电丢失。备份/恢复/恢复出厂;写入前 diff + `--yes` 确认。
- `.fdgprofile` 格式兼容(mac 项目 protocol.md §4 逐字节布局)为加分项,不阻塞 MVP。

工程与合规

- 危险操作分级:LED/震动=安全;config 写=需确认;flash 保存=二次确认;固件升级=永远最后做且 feature-gate 默认关闭(不在本 spec)。
- MIT LICENSE + 双语 README + NOTICE(attribution);主分支不 force push;提交信息描述清楚协议点。
- 蓝牙不投入:无 vendor 接口、仅输入变化时发包,协议死路(mac 与 apex4-linux 双方实测确认)。

## Testing Decisions

好测试只测外部行为(给定字节/事件,断言发出的字节/状态),不测内部实现细节。仓库为全新 Rust workspace,无既有先例;以下接缝(seam)自 M0 起建立,并成为后续测试的先例。理想情况一个最高接缝覆盖尽可能多的行为,实机相关的部分留作人工验证并记入 `docs/verified.md`,不强行自动化。

1. **协议编解码接缝(最高优先,纯函数)**:原始字节 ↔ 领域类型。用调研材料中记录的真实报文样本(输入 report 0x04 各字段、命令回显、LED/config 分块帧、DualSense 输入/输出报文)做金样本测试,不需要硬件。校准常数加一个"照抄守卫"测试:断言常数与 PROTOCOL.md 数值逐字一致,防止后人"顺手修正"。
2. **中继管线接缝**:vendor 输入流 → 虚拟 DS 输入报文 / DS 输出报文 → 物理震动命令。以 trait 抽象 hidraw 与 uhid(读、写、创建虚拟设备),测试注入合成的物理报文序列、收集发出的虚拟报文与转发命令;断言 1000 Hz 流的解析、背键位序、rumble 转发一次、Steam 停止报文识别、上电延迟窗口容忍。
3. **CLI 接缝**:`lfd-stationctl` 对着假传输层(trait 注入)跑,断言写出的命令字节与解析后的输出;diff/确认交互(`--yes`、二次确认)在此层测。
4. **实机验证(人工,不进 CI)**:每条命令在真机上验证后记 `docs/verified.md`;睡眠唤醒/拔插循环、Steam 内陀螺仪与背键绑定等端到端验收项属于此类。

uhid feature report 的"带 report id 前缀、精确长度"这类内核接口契约,以中继管线接缝的 golden 测试固定下来。

## Out of Scope

- 按键映射 + 宏(32 键表,含键鼠目标)——M4。
- ForceAdapt 六模式(`05 A0 01` / `A5 30 06`)——M4。
- LCD 上传(需 XInput 通道 + 有线;XInput 下接口被 xpad 占用,届时 libusb + udev 直通)——M4。
- 本地 Web 面板(axum,127.0.0.1)——M4。
- 每游戏配置档——M4。
- 固件升级——永远最后做,feature-gate 默认关闭,当前完全不做。
- 蓝牙连接(协议死路,勿投入)。
- Windows/macOS 支持;非 Apex 4 的飞智手柄(Vader 系等)适配。
- `.fdgprofile` 之外的第三方格式互导。

## Further Notes

- 协议事实速查(报文逐字节、命令总表、校准、DS 报文陷阱、BT 死路证据)在调研仓库:
  - `/home/pigsy/data/projects/active/flydigi/materials/github/flydigi-apex4-linux/docs/PROTOCOL.md`(接口、输入报文逐字节、命令通道、校准、描述符原文)
  - `/home/pigsy/data/projects/active/flydigi/materials/github/flydigi-space-station-mac/docs/protocol.md`(命令总表、config 790B/LED 500B 逐字节、ForceAdapt、LCD、XInput LED quirk)
  - `/home/pigsy/data/projects/active/flydigi/materials/github/flydigi-space-station-mac/docs/spacestation4-analysis.md`(官方 SDK 完整 k2 命令清单)
  - `/home/pigsy/data/projects/active/flydigi/materials/github/flydigi-apex4-linux/docs/DUALSENSE.md`(uhid/DS 报文编解码与陷阱)、`docs/CONTINUE.md`(测量工具与下一步)
  - 官方空间站 Windows 安装包(行为对照用):`materials/space-station/FlydigiSpaceStation_setup_3.4.4.3_Release.exe`
  - 参考源码:apex4-linux(Python,中继逐行对照)、space-station-mac、openflydigi(均 MIT);flydigi-vader5(GPL-2.0,只看架构不抄代码)
- Windows 对照实验环境:gentoo 的 win2022 虚机,免密 SSH `pigsy@gentoo.local`,USB passthrough,宿主 usbmon 抓包;详见调研仓库 `notes/local-env.md`。本机禁止装 wine/mingw。
- 本机环境:Arch + zen kernel + fish shell;已装 hidapi 0.15.0、python3、cargo/rustup;缺 tshark/evtest/hidrd-tools(用到再装)。GitHub 慢用 `https_proxy=http://127.0.0.1:7890`。
- 开发期手柄可能插着也可能拔掉;发现逻辑幂等是硬要求。
- 限定版(EVA-01 等)同协议不同 DeviceId,info 展示与兼容性可顺带考虑但不承诺。
- 命名 `lfd-stationd`/`lfd-stationctl` 为建议名,可改;仓库为独立新仓(即本仓库)。

## Comments

- 2026-10-21:14 张工单全部实现并合入 integration/mvp(tip 4238bda);实机验证项汇总于 docs/verified.md(32 行待验),插上设备后按 docs/acceptance.md runbook 执行。手柄全程未插,未做任何实机验证;已知待实机裁决点:roll 符号、F2 方向/单位、摇杆 17/19 归属、面键 byte9/10 布局、LED 断电保持(C11)。
