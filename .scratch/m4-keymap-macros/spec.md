# Spec: M4-1 按键映射 + 宏 —— 32 键表与宏区的编解码与 CLI

Status: ready-for-agent
来源:PROMPT.md v1.0 的 M4 迭代清单第一项;布局事实全部来自实测文档(flydigi-space-station-mac protocol.md §4,在 Apex 4 出厂 profile 上验证)。

## Problem Statement

我是玩家,想在 Linux 上给 Apex 4 配置按键映射(比如把 C 键换成十字键上、给某键开连发 turbo)和宏(比如 M1 一键出招),不用回 Windows 空间站。MVP 已经有了配置档整读整写(dump/restore),但 blob 里的键表和宏区对我是不透明字节——我需要工具读懂它们、改它们,并且改动有 diff 确认、断电语义清晰。

## Solution

在既有配置机器之上加两层:

- **协议层(纯函数,离线可测)**:790B config blob 的**键表区(13..108,32 × target/turboEnable/turboFreq)与宏区(230..767,count+offsets+每宏动作序列)的结构化视图**——解析成领域类型、编辑、再序列化回 blob;**未建模字节原样保留**(参考实现纪律)。
- **CLI 层**:`lfd-stationctl keymap show/set` 与 `lfd-stationctl macro show/write`,复用 dump 读与 restore 写路径(diff + `--yes` 门禁、写后不自动 flash 的既有语义),危险分级沿用"config 写 = 需确认"。

## User Stories

1. 作为玩家,我运行 `keymap show`,能看到 32 个键当前的映射(target 语义:本体/重映射到某键/宏/键鼠)、连发设置,这样我能看懂现有配置。
2. 作为玩家,我运行 `keymap set <键> <目标>`,把一个键重映射到另一个键,`--yes` 确认后写入,手柄立即按新映射工作。
3. 作为玩家,我给某键设置/关闭 turbo(连发:enable 0 关/1 按住连发/2 点击切换,频率 turboFreq),这样射击游戏不用狂按。
4. 作为玩家,我运行 `keymap set <键> identity`,把键恢复成自身。
5. 作为玩家,我运行 `macro show`,能看到每个宏(绑定键、使能模式 once/press/click、动作序列:时间点/键/按下或松开)的人话列表。
6. 作为玩家,我写一个简单格式的宏文件(JSON),`macro write <文件>` 写入手柄并自动绑定到指定键,`--yes` 确认。
7. 作为玩家,改键/写宏后我被告知断电会丢、`config save --yes` 才固化(沿用既有文案纪律)。
8. 作为玩家,对不合法的编辑(未知键 id、target 越界、宏超长/超时/格式坏)我在发帧前就得到人话报错,设备不会被写入垃圾。
9. 作为贡献者,键表/宏编解码是纯函数金样本测试覆盖的,改布局必须显式改 fixture,不会悄悄破坏 blob。

## Implementation Decisions

- 键表区布局:offset 13..108,32 项 × (target u8, turboEnable u8, turboFreq u8),index = ControllerKey id 0..31;target 0xFF 或等于自身 id = identity、0x20 = 宏、0xFE = 键鼠、其他 = 重映射到该键 id;turboFreq > 0 且 enable>0 = turbo。
- 宏区布局:offset 230..767,count + 偏移表(maxMacros+1 项)后逐宏 {key, actionCount u16 LE, enable(0 none/1 once/2 press/3 click), N × (t u16 LE,累计 ×10ms, key, event 0 松/1 按)};上限遵守 SS4 常量(MAX_HONG_NUMS 5、每宏 ≤64 步)。
- 序列化纪律:**只重写被编辑的组,其余字节(含未建模区)逐字节保留**——这是参考实现的既定纪律,也是往返一致性的根基。
- CLI 编辑流:读当前槽 blob(复用 config dump 机器)→ 结构化解析 → 应用编辑 → 重序列化 → 与原 blob diff 展示 → `--yes` 后走既有 config restore 写路径(含 LED 原样回写)。不新增独立的设备写入通道。
- 键 id 的人话名(A/B/X/Y/L1…M1..M6/C/Z/Fn/Turbo/Home 等)建一张静态表;用户命令行可用 id 或名字。
- 宏文件格式:JSON(键名/使能/动作数组),版本字段留扩展;解析严格,坏文件不发帧。
- 0xFE(键鼠)target 只做显示与设置透传:其运行时行为由固件在 pad 侧实现,vendor 流仍会上报该键(notes 03 实测),中继无需过滤。

## Testing Decisions

沿用三条既有接缝。金样本来源:①按布局文档手工构造的合成 blob;②真实出厂基线的 config blob(用户设备导出,无个人信息)拷入 tests/fixtures 做真实字节回归。往返测试:解析→不编辑→序列化 == 原字节;解析→单点编辑→序列化 == 只有目标字节变化。CLI 走 FakeTransport 断言写帧与门禁。实机项(改键后游戏内生效、turbo 体感、宏出招)记 verified.md 待验,不虚构。

## Out of Scope

- ForceAdapt(185..224,参数表已备,单独工单)。
- 键鼠(0xFE)目标的固件侧行为、vendor 流过滤。
- LCD、Web 面板、每游戏配置档、固件。
- 宏的图形化编辑器(仅文件导入导出 + show)。
- .fdgmacro(mac 的 JSON 宏库格式)兼容——留作后续加分。

## Further Notes

- 事实速查:`/home/pigsy/data/projects/active/flydigi/impl-notes/06-led-config-blob.md` §3(逐字表)、materials/github/flydigi-space-station-mac/docs/protocol.md §4;参考实现 FlydigiKit 的 MappingConfigParser 对应物。
- 真实基线 blob:`~/lfd-factory-baseline.ap4dump` 的 offset 30..820。
