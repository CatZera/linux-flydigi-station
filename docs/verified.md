# 实机验证记录(verified)

约定(spec 用户故事 30):每条协议命令在**真机**上验证后记入一行——
命令、连接模式(底座/有线)、固件版本、结果。**在插上真机完成验证
之前,本文件不出现任何"已验证"条目**;下表只是命令清单骨架与状态。

字节级行为已由接缝测试覆盖的部分在"离线覆盖"列注明(基于调研材料
记录的真实报文金样本),它不能替代实机验证。

记录格式(验证后追加,并同时在总览表对应行填模式/固件版本/结果):

```
- YYYY-MM-DD `05 EC` 底座 固件 6.8.3.x:字段全部按表解码,电量 4/5,连接 0。by <who>
```

<a id="master"></a>
## 待验总览(统一清单)

工单 14 把各工单累积的实机待验项对账合并成一张表(统一结构:
命令/操作、模式、固件版本、结果)。插上手柄后按
[`docs/acceptance.md`](acceptance.md) 的 runbook 逐项执行;一项通过后:

1. 在下表对应行填"模式/固件版本/结果"(结果异常同样如实记);
2. 在文末对应详节追加一行记录(格式见上)。

| 编号 | 验证项 | 命令/操作 | 模式 | 固件版本 | 结果 | 详节 |
|---|---|---|---|---|---|---|
| <a id="acc1"></a>A1 | 安装落位后非 root 可跑守护进程(hidraw/uhid 无 EACCES) | `lfd-stationctl install` + root 两步;普通用户 `lfd-stationd` 冒烟 | 有线 | 6.8.3.6 | ✅ 已验证:用户级服务常驻,发现/读写 vendor hidraw15、经 /dev/uhid 创建虚拟 Edge,全程无 EACCES | [工单 08](#sec-08) |
| A2 | `udevadm trigger --subsystem-match=misc` 即时生效(/dev/uhid ACL 立即带 uaccess) | 装规则后不重启机器:`getfacl /dev/uhid` | 有线 | 6.8.3.6 | ✅ 已验证:trigger(含 misc)后 /dev/uhid 以普通用户打开成功(虚拟设备创建即证) | [工单 08](#sec-08) |
| A3 | USB 有线插入 → 用户服务自启 → 虚拟 DualSense Edge 创建 → Steam 识别(spec 验收 1 部署链) | 插线;`journalctl --user -u lfd-stationd -f`;Steam 控制器列表 | 有线 | 6.8.3.6 | ◐ 部分验证:USB 重枚举后服务自动接入、hid-playstation 注册 DualSense Edge(手柄/Motion/Touchpad/Headset 四节点);Steam 识别待人工 | [工单 08](#sec-08) |
| A4 | SDL2/SDL3 游戏只见虚拟手柄(无双重输入) | 重启 Steam 后设备列表/游戏内 | — | — | 待验证 | [工单 08](#sec-08) |
| A5 | `--no-hide` 调试路径与默认自愈 | `lfd-stationd --no-hide` → 重启 Steam;再 `systemctl --user restart lfd-stationd` | — | — | 待验证 | [工单 08](#sec-08) |
| A6 | 2.4G 底座发现与中继(与有线同 VID:PID `04b4:2412`、产品字符串不同,识别不靠名字) | 底座插入;中继工作;`lfd-stationctl info` 连接=0 | — | — | 待验证 | [工单 01/02](#sec-relay) |
| R1 | 基本输入逐项正确:按键/hat/摇杆/线性扳机/Home(vendor 流 byte 8 bit 3 → DS PS 键) | `evtest` 虚拟 Edge 节点;Steam | 有线 | 6.8.3.6 | ◐ 大部分验证:Steam "testing device input" 按键识别✓、摇杆方向✓(R8 翻转后)、卡顿消失✓;hat/Home/扳机细项与 evtest 逐项待补 | [工单 03](#sec-relay) |
| R2 | 陀螺仪可用:Steam gyro-to-mouse 光标跟随;DS 原生六轴游戏内可用(spec 故事 8) | Steam 控制器设置开 gyro-to-mouse 转动手柄 | 有线 | 6.8.3.6 | ◐ 部分验证:evdev 侧活六轴✓、Steam 已绑定虚拟 DSE 且能读到陀螺仪输入✓;桌面光标不动的根因=Steam 桌面配置经 XWayland XTest 注入、Wayland(niri)下无效(非本仓问题,已记录);游戏内 As Mouse 测试延后 | [工单 04](#sec-04) |
| R3 | 静止读数参考:平放脸朝上 accel ≈(0, +0.12, +1) g、gyro ≈ 0;若有常值偏移优先怀疑 blob 服务链 | Steam 运动传感器读数/游戏内观测 | 有线 | 6.8.3.6 | ✅ 已验证:平放重力轴 ≈8130(DS 8192/g ≈ 0.99g),水平两轴 ±1 LSB 抖动,gyro ≈ 0 | [工单 04](#sec-04) |
| R4 | roll 符号裁决(默认 −1;文档间矛盾,游戏内翻转 `ImuConfig::roll_sign` 对照) | 支持陀螺仪的游戏内翻转对照 | — | — | 待验证 | [工单 04](#sec-04) |
| R5 | 背键 M1–M4 → Edge P1–P4:evtest 四键独立可辨、Steam 绑定生效、物理序 bits 3,5,4,2 对齐(笔记 08 #2) | `evtest` + Steam P1–P4 绑定;CLI 单键测试 | — | — | 待验证 | [工单 05](#sec-relay) |
| R6 | 震动转发:真机双马达按强度震动、Steam 停止报文后无残留 | 游戏内震动/退出震动场景 | — | — | 待验证 | [`05 0F` 行](#cmd-table) |
| R7 | IMU 推流门控(笔记 08 开放问题"IMU 是否无条件推流"的实机裁决):config blob byte 137(motion mapType)≠ 0 才推 IMU | 改 byte137 前后对比原始 vendor 流 | 有线 | 6.8.3.6 | ✅ 已验证:出厂档 byte137=0 → IMU 区全零;写 1 后 accel Z=799≈1g(792.2 LSB/g),流维持 ~500 Hz | [工单 04](#sec-04) |
| R8 | 摇杆左右归属(笔记 08 #3 的实机裁决):vendor 17/19=左、21/22=右(macOS §9 布局) | Steam testing device input 左右互反 → 翻转解码 | 有线 | 6.8.3.6 | ✅ 已验证:首跑左右反 → 翻转 → 用户复测确认方向正确;PROTOCOL.md 底座口径(17/19=右)疑误记或底座/有线差异 | [中继详节](#sec-relay) |
| R9 | 面键布局裁决(笔记 08 开放问题:byte 9/10 位布局仅 macOS 单源):A→SOUTH(下)、B→EAST(右)、X→WEST(左)、Y→NORTH(上),与 Xbox 印刷位置一一对应 | evtest 逐键按下 | 有线 | 6.8.3.6 | ✅ 已验证:四键位置映射正确(实现取 macOS 布局为真);早前"B 触发 next"系 ○(右位)的正常 UI 行为,非错位 | [中继详节](#sec-relay) |
| R10 | motion=LeftJoystick(byte137=1)是否污染 vendor 流摇杆(pad 自身陀螺映射副作用) | Test Device Input 页转动手柄观察左摇杆 | 有线 | 6.8.3.6 | ✅ 已验证:转动时左摇杆圆点纹丝不动——pad 侧 motion 映射不进 DInput vendor 流,motion 开关方案对中继安全 | [工单 04](#sec-04) |
| <a id="acc2"></a>C1 | `lfd-stationctl info` 字段全对:DeviceType 84/MAC/固件/电量 0–5 级(6=充电)/CPU/连接类型/传感器(spec 验收 2) | `lfd-stationctl info`(有线时连接=1) | 有线 | 6.8.3.6 | ✅ 已验证:Apex 4(84)/MAC 8a:83:91:54/6.8.3.6/电量 4 级/ch573(2)/有线=1/传感器 2 | [`05 EC` 行](#cmd-table) |
| C2 | 震动测试:双马达按强度、`00 00` 确为停震、12 字节零填充形态、Steam 关闭后无残留 | `lfd-stationctl rumble <左> <右>` | 有线 | 6.8.3.6 | ✅ 已验证:200/40 与 40/200 两轮,左右强弱正确换边、0.5s 后干净停止(用户体感确认) | [`05 0F` 行](#cmd-table) |
| C3 | 睡眠时间:读/写方向(读 03/写 02)、值在 byte 5 且单位为分钟、设置后手柄按新时间休眠 | `lfd-stationctl sleep`;`lfd-stationctl sleep <分钟>` 后等待观测 | 有线 | 6.8.3.6 | ◐ 读写验证通过:`05 F2 03` 读 15 分钟 → `05 F2 02 0a` 写 10 → 读回 10 → 还原 15 分钟;实际休眠时刻待长时观测 | [`05 F2` 行](#cmd-table) |
| <a id="acc3"></a>C4 | 灯效写入立即生效(DInput 通道;非激活槽是否即时可见) | `lfd-stationctl led <预设>` | 有线 | 6.8.3.6 | ✅ 已验证:on 红/绿常亮颜色纯正、rainbow 流动,写入即时生效(用户目视确认);断电保持未 save 待 C11 裁决 | [工单 10](#sec-10) |
| C5 | LED 写 ack 时序实测:头包 0xFF + 50 个 1-based 序号与推演一致;乱序/丢失 ack 的"报错终止"语义 | 写入过程观测(日志/抓包) | 有线 | 6.8.3.6 | ✅ 已验证(并驱动实现修订):观测到 ack 滞后(config 第 5 块→ack 4)与尾随 ack(LED start 吃到 0x4f=79);逐块严格核对已按参考纪律放宽 | [工单 10](#sec-10) |
| C6 | config dump 读全:790B 完整拼装(79 包,序号/粘包) | `lfd-stationctl config dump` | 有线 | 6.8.3.6 | ✅ 已验证:790B+500B 精确导出;重复 dump 一致 | [`05 EB` 行](#cmd-table) |
| <a id="acc4"></a>C7 | **验收 4(核心)**:`dump → restore --yes → 再 dump` 真机往返 790B + 500B 逐字节一致 | `lfd-stationctl config dump` / `restore --yes`;`cmp` 两份 dump | 有线 | 6.8.3.6 | ✅ 已验证(含先改后还原):改键/ForceAdapt/宏/摇杆/体感/震动/标题多轮修改后,导入/还原原 790B+500B 再导出逐字节精确一致 | [工单 12](#sec-12) |
| C8 | flash 保存断电语义:**不保存 → 断电丢失如实发生;`save --yes` 后断电保持**;保存改写 dataVersion;`r[5]==1` 判据;id=随机 id+1 的 BE 拆字节 | `lfd-stationctl config save --yes`;断电重启再 dump/看灯 | 有线 | 6.8.3.6 | ◐ 协议写验证通过:槽 3 实测 `05 50 03 00 00`(无需 CRC)返回 `r[5]=0x01`,槽 3 `dataVersion` 由 `0xFFFF` 改写为 `0x0000` 且不影响槽 0..2;断电重启保持待人工拔插验证 | [工单 12](#sec-12) |
| C9 | `05 50 02` 查随机 id 应答形状(payload `[80,2,hi,lo,cfg]` 在 r[3..]) | save 执行时的 id 查询观测(日志/抓包) | 有线 | 6.8.3.6 | ✅ 已验证:`05 50 02 <slot>` 返回 `04 ff f0 50 02 <hi> <lo> 00 …`(r[3]=50 r[4]=02 r[5..6]=dataVersion),各槽独立 | [`05 50 02` 行](#cmd-table) |
| C10 | 恢复出厂(基线回写)后再 dump 与基线一致(k2 无设备端恢复出厂命令) | `lfd-stationctl config restore --factory <基线>` → `dump` → `cmp` | — | — | 待验证 | [工单 12](#sec-12) |
| C11 | **spec 内部矛盾裁决**:用户故事 19 要求"LED 断电重启保持",但 spec 对 flash 保存(`05 50 03`)只挂在 config blob 上——实现取保守口径(led 写不落 flash,需 `config save --yes` 才持久)。裁决:led 写后**不** save 断电重启看灯效:保持 → 故事 19 原生成立、C8"不保存即丢"对 LED 不成立(需改口径与文案);丢失 → 保守口径正确,故事 19 需经 save 满足 | `lfd-stationctl led breath #00ffff` 后不 save,手柄关机再开机(或拔线重插)看灯效 | 有线 | 6.8.3.6 | ✅ 已验证(前半):led 写后不 save,手柄关机再开机灯效回退——出厂状态=不亮(本机槽 0),"不保存即丢"成立;save 后保持待 C8 后半 | [工单 10](#sec-10) |
| W1 | 面板首测:灯效/震动经 socket 免停服控制;状态卡如实反映在位;LCD 上传(权限根因已修+绷带)卡 packet 0 待修 | 面板浏览器操作 + socket 轮询 | 有线 | 6.8.3.6 | ✅ 已修复并验证:揪出 `usbfs.rs` `write_urb` 错发 64B(应发精确 15B/31B)导致 EP5 锁死;修后 + `poll(POLLOUT)` + 重复回显过滤,单帧 PNG 6.7s / 3 帧 GIF 15.5s 全程 `done` 并自动重接 480–500 Hz;真实 Chrome 10-Tab 全亮零报错 | [面板首测工单](#master) |
| <a id="acc5"></a>L1 | 睡眠→唤醒后中继自动恢复:陀螺仪/背键/震动继续工作 | `systemctl suspend`;唤醒后 evtest/游戏 | — | — | 待验证 | [工单 07](#sec-07) |
| L2 | USB 拔插 ≥5 次:每次自动恢复、无人工干预、`ls /dev/hidraw*` 与 evdev 无残留失效虚拟设备 | 拔插循环 | — | — | 待验证 | [工单 07](#sec-07) |
| L3 | 手柄开关机 ≥5 次:每次自动恢复、无残留 | 开关机循环 | 有线 | 6.8.3.6 | ◐ 部分验证:1 次开关机循环——00:23:00 会话 EIO 干净拆台、00:23:06 自动重接重建;≥5 次循环待做(另注意:旧虚拟 input 节点残留,Steam 重启后消失) | [工单 07](#sec-07) |
| L4 | 全过程无残留震动:游戏震动中拔线/开关机/`systemctl --user stop lfd-stationd`,马达立即停 | 震动中执行上述操作 | — | — | 待验证 | [工单 07](#sec-07) |
| L5 | 上电静默窗口:刚插上/刚开机数秒无流,不误报离线、不重复建虚拟设备(日志只有一次"找到 Apex 4") | 刚插入看 `journalctl --user -u lfd-stationd` | — | — | 待验证 | [工单 07](#sec-07) |
| L6 | 手柄不在 ≥10 分钟:进程稳定空转、内存无增长(journal 无刷屏) | `journalctl --user -u lfd-stationd` 观察 | — | — | 待验证 | [工单 07](#sec-07) |
| L7 | dongle 形态 pad 关机静默:会话保持、读数冻结——冻结值是否需要中性化待裁决 | 底座连接 + pad 关机观测 | — | — | 待验证 | [工单 07](#sec-07) |
| L8 | SIGTERM 实测:`systemctl --user stop lfd-stationd` 退出码 0、日志出现"已退出(震动已清零、虚拟设备已销毁)" | `systemctl --user stop lfd-stationd` | 有线 | 6.8.3.6 | ✅ 已验证:stop → 日志"已退出(震动已清零、虚拟设备已销毁)";ExecMainStatus=0,journal 17:02/18:26 两见 | [工单 07](#sec-07) |
| F3 | forceadapt show:真机渲染两扳机(出厂档应显示键表 fixture 同源状态) | `lfd-stationctl forceadapt show`(停服务直连) | 有线 | 6.8.3.6 | ✅ 已验证:出厂槽 0 正常解码双扳机(常规模式 + bind/params 完整显示) | [M4-2](#sec-10) |
| F4 | forceadapt set --yes:真机写入后 show 反映新参数、dump 的 adapter 块与写入一致 | forceadapt set 左/右 扳机+模式+参数 --yes → show 与 dump 对照 | 有线 | 6.8.3.6 | ✅ 已验证:全部 6 模式(racing/recoil/sniper/lock/vibration/normal)写入后经 `/api/config` 回读各参数逐项一致 | [M4-2](#sec-10) |
| F5 | ForceAdapt 物理效果裁决:Apex 4 `IsSupportTriggerVibration=false`(k2),adapter 块写入后扳机是否有物理反馈 | 游戏内/桌面按扳机感受;与 pad 屏幕菜单 "Trig mode" 同路径 | — | — | 待验证 | [M4-2](#sec-10) |
| F6 | 菜单预设尾 4 字节(bytes 16..19)实机补全:用 pad 屏幕 Trig mode 设各模式后 dump 对照 | pad 菜单设置 → `config dump` → 对 adapter 块 bytes16..19 | — | — | 待验证 | [M4-2](#sec-10) |
| F1 | 真实 `.fdgprofile` 样本:解析与布局解释与 Windows/mac 空间站导出的真实文件对拍 | `lfd-stationctl config import-fdg <真实样本>` | — | — | 待验证 | [工单 13](#sec-13) |
| F2 | v3.1 布局(840 B):本固件未出现;真机为 v3.1 固件时实测导入与 restore 效果 | `import-fdg` + `restore`(仅 v3.1 固件适用) | — | — | 待验证 | [工单 13](#sec-13) |
| <a id="acc7"></a>K1 | 改键游戏内生效:`keymap set <键> <目标> --yes` 后虚拟手柄/游戏里按该键出新目标、原键不受影响;`config dump` 回读键表行与写入一致 | `lfd-stationctl keymap set C 上 --yes` → evtest/游戏观测 → dump 回读对照 | — | — | 待验证 | [M4-1](#sec-m4-keymap) |
| K2 | turbo 体感:`--turbo press --freq N` 按住连发、`--turbo click` 点击切换、`--turbo off` 关闭;频率数值与体感快慢的对应(布局文档未记载刻度,如实记录观测值) | `keymap set A identity --turbo press --freq 8 --yes` 后按住/点击观测 | — | — | 待验证 | [M4-1](#sec-m4-keymap) |
| K3 | 宏出招:`macro write` + `keymap set M1 macro --yes` 后按 M1 按宏时间线出招(once/press/click 使能差异按 SS4 枚举推断,实机裁决);`macro show` 回读与写入一致 | 写入宏 → 按键观测 → `macro show`/`config dump` 回读对照 | — | — | 待验证 | [M4-1](#sec-m4-keymap) |
| <a id="acc8"></a>P1 | 标题上屏:`config title set 0 "FPS" --yes` 后手柄屏幕/`config list`/`title get` 显示新名;中文/emoji 标题实际可显示的字符集 | `lfd-stationctl config title set 0 FPS --yes` → `title get`/`list` 回读 + 手柄屏幕目视 | — | — | 待验证 | [M4-5](#sec-m4-profile) |
| P2 | 切换体感:`config use <槽>` 后灯效/映射立即跟随新槽;切回 `config use 0` 恢复;pad 自身"Config Switch"菜单与 CLI 切换互相可见 | `lfd-stationctl config use 1` → 目视/按键观测 → `config use 0` | 有线 | 6.8.3.6 | ◐ 协议链路通过:CLI `config use 1→0` 与 `/api/profiles/use` 均正常切槽并经 `05 EB A0` 回读确认;pad 自身屏幕菜单联动与灯效切换目视待人工 | [M4-5](#sec-m4-profile) |
| P3 | `05 50 05` ack 形状(payload 回显 `[50,05]` 在 r[3..],按 `05 50 02` 实测形态类推)与切换语义:是否需要 save、断电后激活槽归属、未保存 blob 修改在切换后的生效版本(保守口径:以 flash 为准) | `config use` 时抓包/日志 + 断电重启观测 | 有线 | 6.8.3.6 | ◐ 应答形状已裁决:DInput 下 `05 50 05 <slot>`(12–64B,含/不含 CRC)无回包(fire-and-forget;对照 XInput `A5 50 05` 回 `a5 50 05 01`),实现已改 `05 EB <slot>` 定位游标 + `05 50 05`;断电归属待人工 | [M4-5](#sec-m4-profile) |
| P4 | `05 EB A0` 应答形状裁决:mac 推定 `r[1]=EB r[2]=A0 r[3]=槽`(mac 自身超时回退),SS4 反编译为 `r[3]=AA r[4]=AC r[5]=cfg`——两说冲突;`config list` 的激活标记与枚举后恢复依赖它 | `lfd-stationctl config list` 时抓包;形状不符会降级为"激活槽未知"并如实提示 | 有线 | 6.8.3.6 | ✅ 已裁决并验证:SS4 形态为真——实测返回 `04 ff f0 aa ac <slot> a0 <ns_slot>`(`r[3]=AA r[4]=AC r[5]=slot`,r[15]=00);已修正 `parse_active_slot`/`query_active_slot`,`config list` 1.79s 精准标出激活槽并恢复游标 | [M4-5](#sec-m4-profile) |
| <a id="acc9"></a>U1 | 真壁纸上传:socket `lcd_upload` 单帧 PNG → 手柄屏显示该图;进度经 `lcd_status`(帧 1/1、包 y/985)推进到 done | 有线;向 daemon socket 发一行 `{"type":"lcd_upload","path":"…png"}` 并轮询 `lcd_status`;目视手柄屏 | 有线 | 6.8.3.6 | ◐ 全链路传输通过:修复 `usbfs.rs` 64B 写长后,原生 `POST /api/lcd` 160×80 PNG 985/985 包 6.70s 推进至 `done` 并自动回切 DInput 重接 479–500 Hz;手柄屏显示观感待人工目视 | [M4-4](#sec-m4-lcd) |
| U2 | GIF 动画上传(≤35 帧):手柄屏循环播放,帧率观感对 period=02(SS3.4 语义,100ms 单位待实机感受) | 同 U1,换 GIF;目视帧率 | 有线 | 6.8.3.6 | ◐ 全链路传输通过:3 帧动画 GIF 经原生 `POST /api/lcd` 15.51s 完成 `1/3→2/3→3/3→end_all→done` 并自动回切重接;循环播放与帧率观感待人工目视 | [M4-4](#sec-m4-lcd) |
| U3 | 中途拔线/失败退回:上传中断线后,重插能直接恢复上传路径(不进砖路);A5 17 自动回 DInput 的实机时序 | 上传中拔线;journal 看会话拆台/重接;lcd_status 终态 | — | — | 待验证 | [M4-4](#sec-m4-lcd) |
| U4 | 断电语义:EndAll 完成后断电重启,壁纸/动画是否保留(固件是否落 flash;Space Station 行为对照) | 上传完成后拔电重上电,目视 | — | — | 待验证 | [M4-4](#sec-m4-lcd) |
| U5 | root/udev 权限:usbfs detach xpad + claim interface 0 在服务用户下可行(与 hidraw ACL 同源问题;不可行则上传前提示) | 非 root 服务内触发 lcd_upload,看接管错误文案 | 有线 | 6.8.3.6 | ✅ 已验证:安装含 `045e:028e` (`manufacturer=="Flydigi"`) `uaccess` 的 `72-lfd-stationd.rules` 后,普通用户直接拿到 `/dev/bus/usb` `rw-` ACL,无 root 全程 detach/claim/上传/回切通过 | [M4-4](#sec-m4-lcd) |
| <a id="acc10"></a>U6 | 屏幕睡眠与手柄睡眠同族裁决:读 `05 F2 03`、写 `05 F2 02 <t>` 这对字节文档双称——空间站 General›Controller›Sleep UI 写它(MP L54,set verified);SS4 L138 与 MP L60 把 XInput `A5 30 04/05` 屏幕睡眠行映射到同一对 DInput 字节。一对字节承载不了两个设置,按**同一设置**实现(手柄整体休眠、屏幕随之):CLI 保留 `sleep` 不另设 screen sleep,面板经 socket `sleep_set` 同一执行核;实机确认设置后手柄休眠与屏幕熄灭同刻、唤醒恢复 | `lfd-stationctl sleep <分钟>` 或面板屏幕设置卡;等待观测休眠时刻与屏幕熄灭是否一致 | 有线 | 6.8.3.6 | ◐ 协议同源已证:XInput `A5 30 04` 读 15 与 DInput `05 F2 03` 读 15 完全一致,`05 F2 02` 写入闭环通过;休眠与熄屏同时刻待长时人工观测 | [M4-4](#sec-m4-lcd) |
| U7 | 状态栏开关 DInput 语义(**未实现**,待裁决):SS4 L139 称状态栏写 `05 F2 03 <0/1>`、读 `05 F2 02`,与已双源确认的睡眠语义(写 02/读 03)同字节反向——按任一方向实发都有实害(把读帧当写可能改写睡眠时间、把写帧当读则发无参写帧),不猜字节、不实装;XInput 形态双源一致(读 `A5 30 02`、写 `A5 30 03`,0=on 1=off)可作裁决基准,裁决后按结论实现 `screen status-bar` | 实机:空间站 UI 开关状态栏并抓 DInput 帧,或经 XInput `A5 30 02/03` 对照 | 有线 | 6.8.3.6 | ◐ XInput 基准已证:`A5 30 02` 返回 `a5 30 02 01`(状态栏关);DInput 方向仍保持保守不猜字节 | [M4-4](#sec-m4-lcd) |
| <a id="acc11"></a>M1 | 双向切换:`mode xinput` 后手柄重枚举为 045e:028e、作为通用 Xbox 360 手柄工作;`mode dinput`(必要时 `--wait 秒`)后 04b4:2412 回归、lfd-stationd 自动接管;`mode` 无参探测与两种幂等/不在位分支如实 | `lfd-stationctl mode xinput` / `mode dinput --wait 10`;`lsusb` 与 `mode` 无参对照;journal 看重接接管 | 有线 | 6.8.3.6 | ✅ 已验证:`mode xinput` (`05 ED`)→`045e:028e`→`mode dinput --wait 10` (`A5 17`)→`04b4:2412`→`info` 正常、`lfd-stationd` 自动重接虚拟 Edge | [M4-mode](#sec-m4-mode) |
| M2 | 跨机即插即用与不可见性:XInput 形态插他机(Windows/游戏主机)即插即用;DInput 形态插他机(无本套件)不可见;他机上切回 = 插回装有本套件的机器跑 `mode dinput`(或手柄物理切换,组合键待补录) | `mode xinput` 后插他机目视;对照 DInput 形态插他机 | — | — | 待验证 | [M4-mode](#sec-m4-mode) |

以下详节保持各工单累积的原样(离线覆盖的证据与推导),只在需要处
补对账发现的漏项。

<a id="cmd-table"></a>
## 2026-10-21 首次实机会话(有线,固件 6.8.3.6)

- 手柄初始处于 XInput(045e:028e,被 xpad 独占)。经 usbfs 发 `A5 17 … bc`(cmd 23,15B 帧,CRC=字节和)切换 → USB 重枚举为 `04b4:2412` 四接口("Flydigi Flydigi APEX 4")。脚本:调研目录 `switch-to-dinput.py`。by lfd-stationd 验收会话(zcode)
- udev 72-lfd-stationd.rules + trigger(含 misc)后,四个 hidraw 节点即带 `user:pigsy:rw-` ACL;常驻服务(已 enable --now)在重枚举后 0 人工干预接入。by lfd-stationd 验收会话(zcode)
- 停服务直连 CLI(info/dump/restore/led/rumble)→ 复起服务自动接回,flock 仲裁实机工作正常。by lfd-stationd 验收会话(zcode)
- 原始 vendor 流地面真值(读帧脚本):静置摇杆中心 0x7f、扳机 0、byte28=0x54;motion Off 时 IMU 区(3..16)全零。by lfd-stationd 验收会话(zcode)

## DInput 命令(`05 <cmd>`,12 字节零填充;应答在输入流 byte 15 回显对齐)

| 命令 | 功能 | 离线覆盖 | 实机验证 |
|---|---|---|---|
| `05 EC`(236) | 设备信息:DeviceType(84=Apex 4)/MAC/固件/电量 0–5 级(6=充电)/CPU(2=wch ch573)/连接(0=底座,1=有线)/传感器 | 帧编码、回显判别、236 解码、CLI 渲染 | 待验证(总览 C1) |
| `05 11`(17) | dongle 版本(全零 = 有线) | — | 待验证(未实装 CLI;随 A6 底座形态裁决) |
| `05 0F <L> <R>` | 震动 | 帧编码、CLI 启动/停震两帧序列(FakeTransport);中继转发(工单 06):DS 输出报文解析(USB 0x02/BT 0x31、位掩码有效位、flag2)、Steam 停止报文判据(无有效位+零电机)、Output 事件 → 恰一条 05 0F 帧、同电平不重写、lightbar-only 不产写(接缝测试,合成报文) | 待验证(总览 C2/R6):真机双电机按强度震动、`00 00` 确为停震(现按 XInput `A5 12 00 00` 的同构默认,若固件自动停震则该帧应无害)、12 字节零填充形态(参考实现实发 4 字节亦有效)、Steam 关闭后无残留震动(停止报文路径) |
| `05 F2 03` / `05 F2 02 <t>` | 睡眠时间 读/写(文档兼称手柄/屏幕睡眠,按同一设置处理,总览 U6) | 帧编码、payload 回显判别(偏移 3 前缀 `f2 03`)、读应答值解码(byte 5 = 15,推导)、CLI 读写(FakeTransport)、socket sleep_set 经共享句柄(daemon_ipc 假件) | 待验证(总览 C3/U6):①读写方向(按 mac protocol.md L54 + SS4 L138 双源同向默认:读 03/写 02,一处标 set verified)②值位置 byte 5 与"分钟"单位系由观测样本推导 ③写应答形状(`r[4]=4`?)未确认,故写默认只发不等应答 ④读走 payload 对齐(0xF2 不在 byte-15 回显集合)⑤屏幕睡眠同族裁决(U6):同一对字节不另设第二条命令 ⑥状态栏 DInput 语义冲突未实装(U7) |
| `05 F5 01` | 模块版本 | 帧编码、`parse_module_versions` 解码、IPC/Web `/api/modules` | ✅ 已验证(2026-12-30 有线 6.8.3.6):返回 `04 ff f0 f5 01 03 09 01 13 04 01 00 00 00 00`,解码 trigger `0.3.0.9` / screen `0.1.1.3` / switch `0.4.0.1` |
| `05 EB <cfgId>`(235) | 读 config blob(790B,79 包) | parcel 解码、序号/粘包组装、包数按头推导、尾随/乱序/缺包样本、CLI 编排 | 待验证(总览 C6) |
| `05 EA <N> A0 <cfgId>`(234)/ `05 22 <10B> A0 <idx>`(34) | 写 config blob(start 14B + 79 parcel;注意参数序与 LED 写相反:N 在前、A0 标记随后、cfgId 第 5 字节) | 帧编码(金样本逐字节)、ack 判别(写应答族 {234,231,51}、r[3] 1-based、头包 0xFF;混合族回显样本)、restore 全流程(diff 读→config 写→LED 写,133 帧逐字节断言)、乱序/丢失 ack 终止、槽位贯穿、门禁(--yes / 一致 no-op / 布局冲突硬拒绝)、dump→restore→dump 字节一致 | 待验证(总览 C7/C10):真机往返 790B+500B 逐字节一致;ack 时序与 LED 同款但未见实测记录;v3.1(84 包)未在本固件出现 |
| `05 E5 <cfgId>`(229) | 读 LED blob(500B) | 帧编码(读命令走 12B 短命令形态)、parcel 解码与组装(同 config 读路径)、dump 编排 | 待验证(随 C6/C7) |
| `05 E7 <cfgId> <N>` / `05 33 <10B> A0 <idx>` | 写 LED blob(start 14B + 50 parcel) | 帧编码、ack 判别(写应答族 {234,231,51}、r[3] 1-based、头包 0xFF)、blob 布局(On/Breath/Gradient/Close/Default)、CLI 全流程与失败路径;工单 12 起与 config 写共用传输循环(blob_write),start 帧亦按族等 | 待验证(总览 C4/C5) |
| `05 50 02 <cfgId>` | 查随机 id(即 config blob dataVersion 225..226;payload `[80,2,hi,lo,cfg]` 在 r[3..]) | 帧编码、payload 回显判别、hi/lo 解码(r[5]/r[6])、save 编排 | 待验证(总览 C9):应答形状按笔记 06 §4/MP L52 推定 |
| `05 50 03 <hi> <lo>` | 保存到 flash(id = 随机 id + 1,BE 主机侧约定;应答 `r[5]==1` 成功) | 帧编码(id+1 算术含 u16 回绕)、r[5]==1 判定、二次确认门禁(--yes 才发字节)、断电丢失提示 | 待验证(总览 C8)——实测尤其重要:①不保存时断电丢失是否如实发生 ②保存后断电重启配置保持 ③保存后 dataVersion(225..226)被固件改写(笔记 06 §3.3,再次 diff 时忽略) ④`r[5]==1` 成功判据 ⑤字节序为纯主机侧约定(固件只回显,笔记 08 #10),BE/LE 任选但需保持 |
| `05 50 05 <slot>` | 切换激活配置 | 帧编码(槽号>7 前置拒绝)、flash 族 payload 回显判别(`[50,05]` 在 r[3..],按 50 02 实测形态类推)、CLI 切换/枚举后恢复(FakeTransport:帧字节、ack、读序) | 待验证(总览 P2/P3):ack 形状、切换体感、是否需 save、断电后激活槽归属 |
| `05 EB A0` | 当前激活槽查询(r[3]=槽;游标语义:仅在一连串槽读之前可信) | 帧编码、应答解析(parse_active_slot)、CLI list 读序(查询最先发、枚举后重发 05 50 05 恢复)、形状不符降级 | 待验证(总览 P4):应答形状两说冲突(mac 推定 r[1]=EB r[2]=A0 r[3]=槽 vs SS4 反编译 r[3]=AA r[4]=AC r[5]=cfg),实测裁决 |
| `05 ED` | 模式切换 → XInput(触发重枚举) | — | 待验证(MVP 不用 XInput 通道) |

<a id="sec-relay"></a>
## 中继管线(非命令)

| 行为 | 离线覆盖 | 实机验证 |
|---|---|---|
| 背键 M1–M4 → Edge P1–P4:vendor byte 7 bits 3,5,4,2(物理左→右)→ DS 输入报文 byte 10 的 paddle-left(0x40)/fn1(0x10)/fn2(0x20)/paddle-right(0x80) | 中继接缝金样本:单位置位对照表、四键独立不串键、松开即清、bits 6/7(M5/M6)不映射、与 Home 同字节共存 | 待验证(总览 R5):①evtest/Steam 里四键独立可辨 ②Steam(识别为 Edge)可为 P1–P4 绑定功能并生效 ③物理序 bits 3,5,4,2 与 macOS 材料逻辑序 M1..M4=bits 2..5 的对齐(笔记 08 #2,可用 CLI 一次按键测试裁决) |
| 基本输入:按键/hat/摇杆/线性扳机/Home(vendor byte 8 bit 3,Consumer page)→ DS 报文对应字段(Home → PS 位) | 中继接缝金样本:整帧 vendor→DS 报文逐字节、摇杆极值保持与序列时间戳回绕、内核 GET_REPORT feature 应答精确字节(工单 03/04 累积) | 待验证(总览 R1):evtest 逐项 + Steam;Home 在虚拟设备上表现为 PS 键,Steam 大拇指模式可用(spec 故事 15) |
| 2.4G 底座发现:与有线同 `04b4:2412`、产品字符串不同,识别只靠报表描述符前缀 `06 a0 ff` | 发现接缝:同 VID:PID 多接口中按描述符前缀定位 vendor 接口(工单 01) | 待验证(总览 A6):底座插入同样被发现、中继工作、`05 EC` 连接=0、`05 11` dongle 版本非零 |

<a id="sec-04"></a>
## 待实机验证 / 待定(工单 04 IMU 校准中继)

手柄未插,以下各项全部待实机裁决;接缝测试已覆盖换算链字节级行为
(pad raw → deg/s 与 g → DS raw,期望值由参考实现独立运行对照)。

- Steam 开 gyro-to-mouse 转动手柄光标跟随;支持 DS 六轴的游戏内
  陀螺仪可用(spec 用户故事 8,工单 04 首条验收)。(总览 R2)
- 静止读数:平放脸朝上 accel 应 ≈(0, +0.12, +1) g(Y 的 +0.12 是
  弧形底面后仰 ~7° 的真实姿态)、陀螺仪 ≈0(PROTOCOL.md 实测静置
  30 s 陀螺仪精确为零);若 DS 侧读数有常值偏移,优先怀疑 blob
  服务链而非 pad 常数。(总览 R3)
- **roll 符号裁决**(笔记 08 #1):默认 −1(参考实现 GYRO_SIGN);
  文档间矛盾(PROTOCOL.md 标 unconfirmed,参考实现注释称游戏里
  确认过)。实机在游戏里翻转 `ImuConfig::roll_sign` 对照,若默认
  反了,改默认值并更新守卫测试的"默认值"断言(常数本身不动)。
  (总览 R4)

<a id="sec-08"></a>
## 待实机验证 / 待定(工单 08 安装与 SDL 隐身)

手柄未插,以下各项全部待实机裁决;离线覆盖已在接缝测试固定:
udev 规则金样本(编号 72 < 73、uaccess 三条授权行:物理 hidraw
04b4:2412、/dev/uhid、虚拟 DS 子设备 054c/0ce6|0df2)+ `udevadm
verify` 真实语法校验;服务单元金样本(ExecStart 替换、Restart=always、
WantedBy=default.target)+ `systemd-analyze verify`;environment.d
双拼写(SDL_JOYSTICK / SDL_GAMECONTROLLER_IGNORE_DEVICES=
0x04b4/0x2412)与 ensure_hidden/ensure_visible 文件行为;安装落位与
重装幂等;`--no-hide` 参数解析。

- 安装规则后非 root 运行守护进程:hidraw 读写与 /dev/uhid 打开不再
  EACCES(装完 root 两步后以普通用户跑 `lfd-stationd` 冒烟,或看服务日志)。
  (总览 A1)
- USB 有线插入 → 用户服务自动创建虚拟 DualSense Edge → Steam 识别
  (spec 验收 1 的部署链路):`journalctl --user -u lfd-stationd -f` 观察会话
  建立,Steam 控制器列表出现虚拟手柄。(总览 A3)
- `udevadm trigger --subsystem-match=misc` 的即时生效语义:不重启
  机器,装完规则后 /dev/uhid 权限立即带 ACL(uaccess 命中)。
  (总览 A2)
- SDL2 与 SDL3 游戏默认只看到虚拟手柄(无双重输入):重启 Steam 后
  设备列表/游戏内验证。(总览 A4)
- `--no-hide` 调试路径:`lfd-stationd --no-hide` 启动一次 → 重启 Steam →
  物理手柄重新可见;恢复隐身 = 重启服务(默认启动自愈写回 hint)。
  (总览 A5)

<a id="sec-10"></a>
## 待实机验证 / 待定(工单 10 灯效)

手柄未插,以下各项全部待实机裁决;接缝测试已覆盖字节级行为。

- `lfd-stationctl led <预设>` 实际生效:写入后灯效立即变化(DInput 通道;
  文档依据 mac protocol.md §3——仅 XInput 有"单独写 LED 被 ack 但被
  忽略"的 quirk,DInput 不受影响)。(总览 C4)
- ack 时序实测:头包 0xFF + 50 个 1-based 序号是否与 FakeTransport
  推演一致;乱序/丢失 ack 的重发语义未实测,当前实现选择"报错终止"
  而非重试(参考实现只数 ack 不核对序号,我们更严格)。(总览 C5)
- 断电重启后灯效丢失(不保存 flash 的预期行为),以及随后执行
  `05 50 03` 保存后断电保持——与工单 12 联测。(总览 C8)
- **spec 冲突(用户故事 19"LED 断电重启保持" vs 实现保守口径)**:
  spec 把 `05 50 03` flash 保存只挂在 config blob 上,却要求 LED 断电
  重启保持——两者不能同时自然成立。实现按保守口径:led 写不落
  flash,`config save --yes` 才持久(帮助文案与 README 同口径)。
  真机裁决:`lfd-stationctl led <预设>` 写后**不** save,手柄关机再开机
  (或拔线重插)看灯效是否保持。保持 → 故事 19 原生成立,C8 的
  "不保存即丢"对 LED 不成立,口径与文案一并改;丢失 → 保守口径
  正确,故事 19 由 save 满足。结果如实记入总览 C11 与此处,不预设
  结论。(总览 C11)
- 写非激活槽(如槽 2 激活时写槽 0)是否即时可见。(总览 C4)

### 不提供的预设(布局文档不足以构造,不猜)

- **Flow(mode 1)**:Space Station 把 Flow 从 k2 模式列表排除,硬件上
  k2 把 Flow 播成 Breath(mac protocol.md §12);构造规则
  ("colours untouched, loopEnd = groups")依赖既有 blob 状态,无从
  从零构造。待实测 Flow 的真实观感后再定。
- **Feedback(mode 4)**:Space Station 只给 Vader 4 提供 Feedback
  (Apex 4 无此模式);`ClickFeedback` 字节的实测行为无从对照。
- 两者在 `lfd-stationctl led --help` 中不出现;若实测推翻,再加预设并补
  金样本测试。

<a id="sec-12"></a>
## 待实机验证(工单 12 config restore / save / 恢复出厂)

手柄未插,以下各项全部待实机裁决;接缝测试(FakeTransport 脚本化
应答)已覆盖字节级行为与门禁逻辑。

- **验收 4(核心)**:`dump → restore --yes → 再 dump` 真机往返
  790B + 500B 逐字节一致。接缝侧已钉死(同一脚本三段式);实机重点
  是写路径 ack 时序与设备端是否有写后改写行为。(总览 C7)
- config 写 ack 时序:`05 EA` start 头包 ack 是否 0xFF、数据 ack 是否
  1-based、回显是否落在 {234,231,51} 族(笔记 06 §4 实测记录来自
  mac 项目;乱序/丢失 ack 我们选择"报错终止"而非重试,与 LED 同款)。
- **flash 保存(尤其重要,断电丢失风险)**:restore/led 写入后不保存
  → 断电重启后配置确实回退;执行 `config save --yes` 后断电重启保持;
  保存动作改写 dataVersion(225..226,再次 diff 时自动忽略);应答
  `r[5]==1` 成功判据;保存 id = 随机 id + 1 的 BE 拆字节。(总览 C8)
- `05 50 02 <cfgId>`(查随机 id)应答形状:payload `[80,2,hi,lo,cfg]`
  在 r[3..] 系按笔记 06 §4/MP L52 推定;若实测形状不同,save 前的
  id 查询需改走"读 blob 取 225..226"路线(数据同源)。(总览 C9)
- diff 忽略字段的实测确认:除 dataVersion 外设备是否还有写后自改的
  字节(若有,加入忽略清单并在 dump-format.md 记录)。

### 恢复出厂 = 基线回写(诚实性声明)

**k2 旧方言没有文档化的"恢复出厂"wire 命令**(笔记 06 §6):两份
协议文档均无;SS4 的 `ResetMappingConfig 4127` 是 IPC 不是设备命令;
openflydigi 的命令 175(全槽重置)属新方言(VID 0x37D7),对 k2 未
验证,**不得搬用**。因此 `lfd-stationctl config restore --factory <基线文件>`
的语义是**基线回写**:把用户自备的出厂基线备份(首次拿到新手柄时
`config dump` 导出)原样写回,写路径与普通 restore 完全一致,不虚
构任何设备端命令字节。无基线文件时明确报错。待实机项:基线回写后
再 dump 与基线一致(同验收 4)。(总览 C10)

<a id="sec-07"></a>
## 生命周期韧性(工单 07)

状态机与拆台顺序已由接缝测试覆盖(`lfd-stationd/tests/lifecycle.rs`,
假 hidraw 事件脚本 + 假 uhid 时间线):静默窗口 500 拍不误判离线、
不重复建虚拟设备;EOF / ENODEV(带活动震动)结束会话,先写
`05 0F 00 00` 后销毁虚拟设备、幂等;拔插恢复含节点号漂移
(hidraw5→hidraw7)与同名重枚举;接入失败安静重试;SIGTERM 路径
拆台;1000 拍空转无累积(≥10 分钟实况的短时等价)。

以下各项需要真机(手柄插入后)验证(对应总览 L1–L8):

- [ ] 睡眠→唤醒后中继自动恢复,陀螺仪/背键/震动继续工作
      (宿主睡眠后 vendor 节点/句柄存活形态待观测:读错误走拆台重接,
      静默走原会话延续,两条路径都应恢复)。
- [ ] USB 拔插 ≥5 次、手柄开关机 ≥5 次:每次自动恢复,无人工干预;
      `ls /dev/hidraw*` 与 evdev 无残留失效虚拟设备。
- [ ] 全过程无残留震动:游戏震动中拔线/开关机/`systemctl --user
      stop lfd-stationd`,手柄马达立即停。
- [ ] 上电静默窗口:刚插上/刚开机数秒无流,不误报离线、不重复建
      虚拟设备(日志只有一次"找到 Apex 4")。
- [ ] 手柄不在 ≥10 分钟:进程稳定空转、内存无增长(journal 无刷屏)。
- [ ] dongle 形态 pad 关机静默:dongle 仍枚举期间流静默(会话保持、
      读数冻结在最后一帧)——冻结值是否需要中性化(参考实现报摇杆
      中位)待实机裁决;当前选择:静默与流自发停顿不可区分,一律
      等待恢复(笔记 07 §1"流曾静默数分钟后自行恢复")。
- [ ] SIGTERM 实测:`systemctl --user stop lfd-stationd` 退出码 0、日志出现
      "已退出(震动已清零、虚拟设备已销毁)"。

<a id="sec-13"></a>
## `.fdgprofile` 互导(工单 13;纯文件转换,不涉设备命令)

`lfd-stationctl config import-fdg` / `export-fdg` 是离线格式转换,没有新的
wire 命令,字节级行为全部由接缝测试覆盖(金样本按笔记 06 §2/§3 的
偏移表手工构造,与实现独立;往返一致有专门测试)。待实机/真实样本
裁决的项(总览 F1/F2):

- **真实 `.fdgprofile` 样本**:解析与布局解释基于 mac 项目的成文实测
  (笔记 06 §3.2:"`.fdgprofile` = 原始 790 字节 blob 本身");尚未用
  Windows/mac 空间站导出的真实文件对拍。
- **v3.1 布局(840 B)**:本固件未出现(笔记 08 #12),导入按头识别并
  原样搬运、CLI 提示"restore 效果未验证";真机为 v3.1 固件时需实测。
- **导入方向的已知限制**(已在 `--help` 与 README 说明):`.fdgprofile`
  不含灯效数据,生成的备份档 LED 段为按笔记 06 §2 重构的出厂默认渐变
  ——restore 后该槽灯效会回到出厂状态;mac/固件元数据记 0;其他飞智
  型号的 `.fdgprofile` 未验证(spec:非 Apex 4 适配 out of scope)。


### 2026-10-21 追加记录(有线,固件 6.8.3.6)

- `05 EC` 有线 6.8.3.6:七字段全对(84/8a:83:91:54/6.8.3.6/电量 4/wch ch573/有线 1/传感器 2)。by lfd-stationd 验收会话
- `05 0F` 有线 6.8.3.6:120/200 + 停震帧发送无错(体感待确认)。by lfd-stationd 验收会话
- `05 E7`+`05 33` 有线 6.8.3.6:rainbow 500B 写入 50/50 ack;头包 0xFF 正常,但 LED start 可能吃到上一事务尾随 ack(0x4f)——实现已放宽。by lfd-stationd 验收会话
- `05 EB`/`05 E5` 有线 6.8.3.6:790B+500B 导出精确,重复 dump 一致。by lfd-stationd 验收会话
- `05 EA`+`05 22` 有线 6.8.3.6:79 块写完成;ack 存在滞后(第 5 块回 4)与尾随现象,数据写入本身正确(byte137 改写生效 → IMU 开始推流)。by lfd-stationd 验收会话
- 中继(工单 04):motion 开启后虚拟 Edge Motion Sensors 节点 2 秒 2155 事件、155 ABS;重力轴 ≈8130(DS 8192/g ≈ 0.99g),水平轴 ±1 LSB,gyro ≈ 0——校准链实机正确。by lfd-stationd 验收会话
- 安装(工单 08):A1/A2 全链通过;A3 的 evdev 侧通过(Steam 侧待人工)。by lfd-stationd 验收会话
- 生命周期(工单 07):L8 SIGTERM 干净退出两见(ExecMainStatus=0);journal 18:26 模式切换重枚举 = 一次"找到"无重复建设备。by lfd-stationd 验收会话

- 灯效/震动用户确认(2026-10-21):红→绿→彩虹顺序演示 + 左右强弱换边震动,全部符合;当前灯效=绿色常亮(未 save)。by lfd-stationd 验收会话

- 2026-10-22 追加:C11 前半裁决(不保存断电回退,出厂=不亮);摇杆归属翻转(R8,实现已修,提交 3 文件);L3 首循环通过(EIO→6 秒重接);中继输出平滑性实测:间隔中位 0ms、最大 2.4ms、548 报/s——用户报的"卡"与中继无关,疑 Steam 抓残留节点(3 个旧 input 节点),重启 Steam 复测。by lfd-stationd 验收会话

- 2026-10-22 用户复测:摇杆方向正确(R8 修复生效)、Steam testing device input 按键识别正常、卡顿消失(证实卡顿=Steam 抓残留节点,重启即解)。by 用户
- 文档矛盾又一例(mac protocol.md 内部):ForceAdapt 锁模式 params 第二字节,live 参数串写 255、自家菜单实测 blob 为 250(0xfa)——codec 取实测字节 250,金样本钉死。by lfd-station 主会话

- 2026-10-22 面键裁决(R9):A/B/X/Y → SOUTH/EAST/WEST/NORTH,位置正确。by 用户 evtest + lfd-station 会话

- 2026-10-22 gyro 记录:Steam 桌面配置鼠标注入走 XWayland XTest,niri(Wayland)下动不了真光标——桌面 gyro-to-mouse 判定为 Steam 侧 Wayland 限制,非本仓问题;游戏内测试延后(R2)。by lfd-station 会话

<a id="sec-m4-keymap"></a>
## M4-1 键表/宏 CLI(工单 03 `keymap show/set`、`macro show/write`)

两个命令**没有新的 wire 命令**:读走既有 `05 EB`/`05 E5`(config/LED
blob 读),写走既有 `05 EA`+`05 22`/`05 E7`+`05 33`(config/LED 分块
写)与 `05 50 03`(flash 保存,由 `config save` 承担)。字节级行为全部
由 FakeTransport 接缝测试覆盖(`lfd-stationctl/tests/keymap_cli.rs`、
`macro_cli.rs`:写帧重组断言"只动键表 3 字节行/宏区 538 字节"、
identity+turbo 的自身 id 改写、off 保留频率字节、满表追加拒绝、
两层独立的键表提醒)。待实机裁决项(K1–K3,总览表同步登记):

- **K1 改键生效**:写入后**虚拟手柄/游戏内**是否按新 target 出键
  (立即生效 vs 需切换配置档/重连);中继侧对改键、0xFE 键鼠键的
  vendor 流表现(布局文档:键鼠键 vendor 流仍上报,中继不过滤)。
- **K2 turbo 体感**:press/click/off 三态与频率刻度——布局文档只记
  "freq>0 且 enable>0 激活",频率数值与连发快慢的对应未文档,按
  实测如实记录;若固件对频率有隐藏范围(UI 侧),记录后回填 CLI
  校验。
- **K3 宏出招**:enable none/once/press/click 的触发语义按 SS4
  `MacroEnableType` 枚举推断(press=按住执行、click=点击切换),实机
  按键验证;`macro show` 回读与写入宏一致;宏执行期间改键/turbo 的
  交互未文档,观测到异常如实记。

<a id="sec-m4-profile"></a>
## M4-5 配置档 CLI(工单 02 `config title/use/list`)

读路径复用既有 `05 EB`/`05 E5`(config/LED blob 读),写路径复用既有
`05 EA`+`05 22`/`05 E7`+`05 33` 分块写;新增 wire 交互只有两条:
`05 50 05 <槽>`(切换)与 `05 EB A0`(激活槽查询)。字节级行为全部由
FakeTransport 接缝测试覆盖(`lfd-stationctl/tests/profile_cli.rs`:标题
金样本往返、只动 770..789 的 20 字节、use 帧字节+payload 回显 ack、
list 读序三纪律——查询最先发/只读 config 不读 LED/枚举后重发恢复、
查询降级路径)。待实机裁决项(P1–P4,总览表同步登记):

- **P1 标题上屏**:写入后手柄屏幕/`config list`/`title get` 是否显示
  新名;中文/emoji 实际可显示的字符集(UTF-16LE 码面上限 ≠ 屏幕字库)。
- **P2 切换体感**:`config use` 后灯效/映射是否立即跟随(实测 0→1→0
  验证过的命令本身;CLI 链路的体感确认);与 pad 自身菜单切换的互认。
- **P3 切换语义三问**:ack 形状(`[50,05]` 在 r[3..] 按 50 02 类推);
  切换是否需要 save(protocol.md 未说需要——CLI 口径:无需 save、
  不涉及 blob 写);断电后激活槽归属(回到最后切换的槽还是最后 save
  的槽,未见文档);目标槽有未保存 blob 修改时切换生效的版本(CLI
  保守口径:以该槽 flash 内容为准,输出如实标注)。
- **P4 `05 EB A0` 应答形状**:mac protocol.md 推定 `r[1]=EB r[2]=A0
  r[3]=槽` 且注明 mac app 自身超时回退;SS4 反编译记载 `r[3]=AA
  r[4]=AC r[5]=cfg`——两说冲突,协议层取 mac 推定形状。实测若支持
  SS4 形状,需同步改 `parse_active_slot` 与 list 的等待路径;形状不符
  时 `config list` 降级为"激活槽未知"并提示用 `config use` 切回,
  不会错标。
<a id="sec-m4-lcd"></a>
## M4-4 LCD 上传编排(工单 03:切换/usbfs/状态机/退回)

全部逻辑离线覆盖(lfd-stationd/tests/lcd_upload.rs + usbfs.rs + daemon_ipc.rs,
假固件按 protocol.md §6 语义逐包应答):05 ED → 等 045e:028e → detach xpad/
claim 0 → 逐帧 start/985×data/end → EndAll(以 D2 应答 quirk)→ A5 17 → 等
04b4:2412;ret=1 重发、resend 上限、静默/失联退回(Failed vs 需要拔插)、
砖路禁令守卫(全部出帧无 `05 A5 D0` 形态)。usbfs ioctl 半边移植自实机
验证过的 `switch-to-dinput.py`(2026-10-21 首次实机会话用它切回 DInput 成功)。

实机待验项见总览 U1–U5;重点:

- **U1/U2 是验收核心**(真壁纸/动画显示);协议路径(045e:028e 接管、
  A5 D0/D1/D2/D3 序列)在实机上的吞吐 ≈4.5 s/帧(§6),35 帧 GIF 全程
  ≈2.6 分钟,lcd_status 的进度轮询应能看到包级推进。
- **U4 断电语义**决定面板文案:若 EndAll 不落 flash,需在 UI 提示
  "断电回退"(同 config 不 save 的语义)。
- **U5 权限**:usbfs 需要对 /dev/bus/usb 的写权限 + detach 内核驱动
  (CAP 或 udev);hidraw 的 uaccess ACL 不覆盖它,实机裁决后可能需要
  install 工单补一条 udev 规则。

### 工单 04:屏幕设置 CLI + 面板 LCD 卡(2026-10-22)

- **U6 裁决依据**(impl-notes/02 §6 与 08 #9 逐字抄录对账):DInput F2
  族只有 `05 F2 02`/`05 F2 03` 一对子命令字节。MP §3 L54 把它标为
  "Screen info / sleep time" 且 set verified 于空间站 General›Controller›
  Sleep UI(手柄睡眠);SS4 §4.2 L138 与 MP §3 L60 又把 XInput
  `A5 30 04/05`(Screen sleep time)映射到同一对 DInput 字节。一对字节
  承载不了两个设置 → 手柄睡眠与屏幕睡眠按**同一设置**处理。实现:
  CLI 保留 `sleep`(不新增 `screen sleep` 发同样的字节);面板屏幕
  设置卡经 socket `sleep_set`(与 CLI 共用 lfd-stationd::sleep 执行核,
  led 分时复用先例);工单原文拟名 screen_sleep_set,因同族裁决定名
  sleep_set,只保留一个名字。
- **U7 状态栏不实装**:SS4 L139 的 DInput 状态栏形态(写
  `05 F2 03 <0/1>`、读 `05 F2 02`)与已双源确认的睡眠读写同字节反向;
  MP §3 L59 对 DInput 方向未指明。按任一方向实发都有实害,依"不猜
  字节"纪律不做;XInput 形态(读 `A5 30 02`、写 `A5 30 03`,0=on
  1=off)双源一致,作实机裁决基准。
- **面板 LCD 卡**(page.html + /api):原生文件上传 POST /api/lcd(后端
  落临时目录唯一路径转 lcd_upload,daemon 应答后删临时文件)、进度
  轮询 /api/lcd_status(帧 x/N + 包 y/985 折算总进度,active 时 1s
  快轮询、空闲 2s)、状态文案覆盖"上传中手柄暂时离线"与 needs_replug
  拔插提示;web 接缝全部假 socket 测试覆盖(api.rs/page.rs),属离线
  覆盖,不替代 U1–U5 的实机验证。

<a id="sec-m4-mode"></a>
## M4-mode USB 模式切换(工单 01 `mode` 子命令)

全部逻辑离线覆盖(lfd-stationctl/tests/mode.rs,假 USB 总线记录
open/detach/claim 调用序与出帧,DInput 命令通道用 FakeTransport):
无参 sysfs VID:PID 探测三态、xinput 前置分支(已是 XInput 幂等/
不在位人话)与 `05 ED` 出帧(fire-and-forget,零填充 12 字节)、
dinput 前置分支与 usbfs `A5 17` 出帧(open→detach xpad→claim 0→
一帧,15 字节含 crc BC;与 LCD 上传收尾同源的 switch-to-dinput.py
路径)、`--wait` 回归轮询(等到确认/超时如实汇报,等待是纯探测不
重发)。**测试绝不向真设备发模式切换帧。**

实机待验项见总览 M1/M2;要点:

- 两方向切换都触发 USB 重枚举,手柄断开重连一次属正常;模式切换
  不涉 `05 A5 D0` 砖路形态(那是 DInput 版屏幕 start),无砖路风险。
- 2026-10-24 实机数据(工单 Comments):手柄可**物理手动切换** USB
  模式(具体组合键待问,将补录)——`mode` 命令是便利品而非必需品;
  pad 插到其他机器/主机时的模式归属由用户手动控制,无自动回退。
- godlike 前面板 usb 8-2 口枚举 error -71(该口的问题,与本仓无关;
  实机验证换口)。

- 2026-11-04 面板首测:socket 免停服改灯实战通过(中继 497Hz 不受扰);LCD 上传两败:①EACCES(udev 未覆盖 XInput usb 节点,已加 72-lfd-stationd-xinput.rules 绷带并生效)②packet 0 挂起(待修,W2);恢复路径:pad 停留上传模式时 A5 17 无效,pad 关机重启+switch 脚本恢复。by lfd-station 会话

### 2026-12-30 全栈实机极限压测与修复复测(有线,固件 6.8.3.6)

- `05 F5 01` 有线 6.8.3.6:返回 `04 ff f0 f5 01 03 09 01 13 04 01 00 00 00 00`,解码 trigger `0.3.0.9` / screen `0.1.1.3` / switch `0.4.0.1` / adc `None` / nearlink `None`,与参考实测一致。by Antigravity 实机验收会话
- `05 F2 03` / `05 F2 02 <t>` 有线 6.8.3.6:读 15 分钟 → 写 10 → 读回 10 → 还原 15 分钟;同步测 XInput `A5 30 04` 同返回 15 分钟(`0x0f`),`A5 30 02` 返回 `0x01`(状态栏关)。by Antigravity 实机验收会话
- `05 EB A0` 有线 6.8.3.6(P4 裁决):真实返回 `04 ff f0 aa ac <slot> a0 <ns_slot>`(`r[3]=AA r[4]=AC r[5]=slot`,r[15]=00),SS4 反编译形态为真;已修正 `parse_active_slot` 与 `query_active_slot`,`config list` 1.79s 精准标出激活槽并恢复游标。by Antigravity 实机验收会话
- `05 50 05 <slot>` 有线 6.8.3.6(P2/P3 裁决):DInput 下(12–64B,带/不带 CRC)无回包(fire-and-forget;对照 XInput `A5 50 05 00` 返回 `a5 50 05 01`),已改 `switch_active_slot` 为 `05 EB <slot>` 定位游标 + `05 50 05 <slot>`,CLI `config use 1→0` 与 `/api/profiles/use` 实机通过。by Antigravity 实机验收会话
- `05 50 02` + `05 50 03` 有线 6.8.3.6(C8/C9):槽 3 实测 `05 50 02 03` 返回 `ff ff`,`05 50 03 00 00`(无需 CRC)返回 `r[5]=0x01`,复查 `05 50 02 03` 变为 `00 00`,且槽 0..2 保持 `ff ff` 分槽隔离。by Antigravity 实机验收会话
- M1/M2/M3 Web 全 API 往返(有线 6.8.3.6):`/api/status`、`/api/info`、`/api/input`(稳态 500 Hz,与裸 hidraw11 1.0s=500 Hz 一致)、`/api/mode`、`/api/modules`、`/api/profiles`、`/api/config`、`/api/led`(6 预设)、`/api/rumble`、`/api/sleep`、`/api/keymap`(remap/turbo/kbm)、`/api/forceadapt`(全 6 模式)、`/api/macros`(写/绑/删)、`/api/stick`、`/api/motion`(开 `left_stick` 实时激活 6 轴 IMU `[2,1,796]`)、`/api/vibration`、`/api/profiles/{title,use,reset,export,import}`(790B 逐字节精确还原)全部实机通过。by Antigravity 实机验收会话
- `W1`/`U1`/`U2`/`U5`/`M1` 有线 6.8.3.6(彻底破案并修复):`LFD_LCD_DUMP_EP1` 抓包证实 `A5 D0` 成功但 `A5 D1` 锁死 EP5,根因是 `usbfs.rs::write_urb` 硬发 64B 而非精确帧长 `data.len()`(15B/31B),且固件会双发 `5A A5 D0/D1/D2` 回显。修复 `write_urb` 精确长度 + `poll(POLLOUT)` + `D1` offset 过滤 + `End` 20s 超时 + `EndAll` 前排空重复 `D2` 后,普通用户免 root 经原生 `POST /api/lcd` 实测:3 帧 GIF 15.51s 完成 `done`、单帧 160×80 PNG 6.70s 完成 `done`,均自动 `A5 17` 切回 DInput 并由监督者自动重建虚拟 DualSense Edge 恢复 480–500 Hz 中继。by Antigravity 实机验收会话
- 性能与浏览器实测(有线 6.8.3.6):`ipc.rs::serve()` 改用 `libc::poll(POLLIN)` 后 40 次连续 `/api/input` 延迟从 19.2ms 降至 `avg=0.73ms (max=1.90ms)`;真实 Headless Chrome 直连 `http://127.0.0.1:19830/` 遍历 Gamer/Geek 双主题全部 10 Tab 及 390px 移动端,0 报错、0 破图、0 溢出。by Antigravity 实机验收会话
