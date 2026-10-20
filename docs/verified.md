# 实机验证记录(verified)

约定(spec 用户故事 30):每条协议命令在**真机**上验证后记入一行——
命令、连接模式(底座/有线)、固件版本、结果。**在插上真机完成验证
之前,本文件不出现任何"已验证"条目**;下表只是命令清单骨架与状态。

字节级行为已由接缝测试覆盖的部分在"离线覆盖"列注明(基于调研材料
记录的真实报文金样本),它不能替代实机验证。

## DInput 命令(`05 <cmd>`,12 字节零填充;应答在输入流 byte 15 回显对齐)

| 命令 | 功能 | 离线覆盖 | 实机验证 |
|---|---|---|---|
| `05 EC`(236) | 设备信息:DeviceType(84=Apex 4)/MAC/固件/电量 0–5 级(6=充电)/CPU(2=wch ch573)/连接(0=底座,1=有线)/传感器 | 帧编码、回显判别、236 解码、CLI 渲染 | 待验证 |
| `05 11`(17) | dongle 版本(全零 = 有线) | — | 待验证(工单 09) |
| `05 0F <L> <R>` | 震动 | 帧编码、CLI 启动/停震两帧序列(FakeTransport);中继转发(工单 06):DS 输出报文解析(USB 0x02/BT 0x31、位掩码有效位、flag2)、Steam 停止报文判据(无有效位+零电机)、Output 事件 → 恰一条 05 0F 帧、同电平不重写、lightbar-only 不产写(接缝测试,合成报文) | 待验证(工单 06/09):真机双电机按强度震动、`00 00` 确为停震(现按 XInput `A5 12 00 00` 的同构默认,若固件自动停震则该帧应无害)、12 字节零填充形态(参考实现实发 4 字节亦有效)、Steam 关闭后无残留震动(停止报文路径) |
| `05 F2 03` / `05 F2 02 <t>` | 睡眠时间 读/写 | 帧编码、payload 回显判别(偏移 3 前缀 `f2 03`)、读应答值解码(byte 5 = 15,推导)、CLI 读写(FakeTransport) | 待验证(工单 09):①读写方向(按 mac protocol.md L54 + SS4 L138 双源同向默认:读 03/写 02,一处标 set verified;status bar 用法材料冲突待实机裁决)②值位置 byte 5 与"分钟"单位系由观测样本推导 ③写应答形状(`r[4]=4`?)未确认,故写默认只发不等应答 ④读走 payload 对齐(0xF2 不在 byte-15 回显集合) |
| `05 F5 01` | 模块版本 | — | 待验证 |
| `05 EB <cfgId>`(235) | 读 config blob(790B,79 包) | parcel 解码、序号/粘包组装、包数按头推导、尾随/乱序/缺包样本、CLI 编排 | 待验证(工单 11) |
| `05 EA`/`05 22` | 写 config blob | — | 待验证(工单 12) |
| `05 E5 <cfgId>`(229) | 读 LED blob(500B) | 帧编码(读命令走 12B 短命令形态)、parcel 解码与组装(同 config 读路径)、dump 编排 | 待验证(工单 10/11) |
| `05 E7 <cfgId> <N>` / `05 33 <10B> A0 <idx>` | 写 LED blob(start 14B + 50 parcel) | 帧编码、ack 判别(写应答族 {234,231,51}、r[3] 1-based、头包 0xFF)、blob 布局(On/Breath/Gradient/Close/Default)、CLI 全流程与失败路径 | 待验证(工单 10) |
| `05 50 03 <hi> <lo>` | 保存到 flash | — | 待验证(工单 12;led 断电保持依赖此命令) |
| `05 50 05 <slot>` | 切换激活配置 | — | 待验证 |
| `05 ED` | 模式切换 → XInput(触发重枚举) | — | 待验证 |

## 中继管线(非命令)

| 行为 | 离线覆盖 | 实机验证 |
|---|---|---|
| 背键 M1–M4 → Edge P1–P4:vendor byte 7 bits 3,5,4,2(物理左→右)→ DS 输入报文 byte 10 的 paddle-left(0x40)/fn1(0x10)/fn2(0x20)/paddle-right(0x80) | 中继接缝金样本:单位置位对照表、四键独立不串键、松开即清、bits 6/7(M5/M6)不映射、与 Home 同字节共存 | 待验证(工单 05):①evtest/Steam 里四键独立可辨 ②Steam(识别为 Edge)可为 P1–P4 绑定功能并生效 ③物理序 bits 3,5,4,2 与 macOS 材料逻辑序 M1..M4=bits 2..5 的对齐(笔记 08 #2,可用 CLI 一次按键测试裁决) |

记录格式(验证后追加):

```
- YYYY-MM-DD `05 EC` 底座 固件 6.8.3.x:字段全部按表解码,电量 4/5,连接 0。by <who>
```

## 待实机验证 / 待定(工单 04 IMU 校准中继)

手柄未插,以下各项全部待实机裁决;接缝测试已覆盖换算链字节级行为
(pad raw → deg/s 与 g → DS raw,期望值由参考实现独立运行对照)。

- Steam 开 gyro-to-mouse 转动手柄光标跟随;支持 DS 六轴的游戏内
  陀螺仪可用(spec 用户故事 8,工单 04 首条验收)。
- 静止读数:平放脸朝上 accel 应 ≈(0, +0.12, +1) g(Y 的 +0.12 是
  弧形底面后仰 ~7° 的真实姿态)、陀螺仪 ≈0(PROTOCOL.md 实测静置
  30 s 陀螺仪精确为零);若 DS 侧读数有常值偏移,优先怀疑 blob
  服务链而非 pad 常数。
- **roll 符号裁决**(笔记 08 #1):默认 −1(参考实现 GYRO_SIGN);
  文档间矛盾(PROTOCOL.md 标 unconfirmed,参考实现注释称游戏里
  确认过)。实机在游戏里翻转 `ImuConfig::roll_sign` 对照,若默认
  反了,改默认值并更新守卫测试的"默认值"断言(常数本身不动)。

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
  EACCES(装完 root 两步后以普通用户跑 `apex4d` 冒烟,或看服务日志)。
- USB 有线插入 → 用户服务自动创建虚拟 DualSense Edge → Steam 识别
  (spec 验收 1 的部署链路):`journalctl --user -u apex4d -f` 观察会话
  建立,Steam 控制器列表出现虚拟手柄。
- `udevadm trigger --subsystem-match=misc` 的即时生效语义:不重启
  机器,装完规则后 /dev/uhid 权限立即带 ACL(uaccess 命中)。
- SDL2 与 SDL3 游戏默认只看到虚拟手柄(无双重输入):重启 Steam 后
  设备列表/游戏内验证。
- `--no-hide` 调试路径:`apex4d --no-hide` 启动一次 → 重启 Steam →
  物理手柄重新可见;恢复隐身 = 重启服务(默认启动自愈写回 hint)。

## 待实机验证 / 待定(工单 10 灯效)

手柄未插,以下各项全部待实机裁决;接缝测试已覆盖字节级行为。

- `apex4ctl led <预设>` 实际生效:写入后灯效立即变化(DInput 通道;
  文档依据 mac protocol.md §3——仅 XInput 有"单独写 LED 被 ack 但被
  忽略"的 quirk,DInput 不受影响)。
- ack 时序实测:头包 0xFF + 50 个 1-based 序号是否与 FakeTransport
  推演一致;乱序/丢失 ack 的重发语义未实测,当前实现选择"报错终止"
  而非重试(参考实现只数 ack 不核对序号,我们更严格)。
- 断电重启后灯效丢失(不保存 flash 的预期行为),以及随后执行
  `05 50 03` 保存后断电保持——与工单 12 联测。
- 写非激活槽(如槽 2 激活时写槽 0)是否即时可见。

### 不提供的预设(布局文档不足以构造,不猜)

- **Flow(mode 1)**:Space Station 把 Flow 从 k2 模式列表排除,硬件上
  k2 把 Flow 播成 Breath(mac protocol.md §12);构造规则
  ("colours untouched, loopEnd = groups")依赖既有 blob 状态,无从
  从零构造。待实测 Flow 的真实观感后再定。
- **Feedback(mode 4)**:Space Station 只给 Vader 4 提供 Feedback
  (Apex 4 无此模式);`ClickFeedback` 字节的实测行为无从对照。
- 两者在 `apex4ctl led --help` 中不出现;若实测推翻,再加预设并补
  金样本测试。
