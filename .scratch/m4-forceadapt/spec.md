# Spec: M4-2 ForceAdapt 扳机六模式 —— adapter 块编解码与 CLI

Status: ready-for-agent
来源:PROMPT.md v1.0 M4 清单第二项;参数表/预设字节为真机实测(mac protocol.md §4,fw 6.8.3.0,2026-09-02)。

## Problem Statement

我是玩家,想在 Linux 上配置 Apex 4 的 ForceAdapt 扳机效果(六模式:常规/赛车/机枪后坐力/狙击/扳机锁/握把同步震动),不用回 Windows 空间站。配置存在 790B blob 的 adapter 块里,我需要工具读懂、修改它,并遵守既有的 diff+确认+断电语义。

## Solution

- **协议层**:`TriggerAdapter` 20 字节结构化视图(L=185..205、R=205..225):mode 枚举(0–5)、bind 块(type/filter/scale/params[5]/border)、params[5](按模式命名);菜单预设构造器(实测字节);按 UI 范围校验;写回只动该侧 20 字节,其余 blob 保留。
- **CLI 层**:`lfd-stationctl forceadapt show [槽]` 与 `forceadapt set <L|R> <模式> [参数…] [--yes]`,复用既有 restore 机器与门禁。

## User Stories

1. 作为玩家,`forceadapt show` 人话显示左右扳机当前模式与参数。
2. 作为玩家,`forceadapt set R lock --pos 80` 一类命令设置效果,`--yes` 后写入。
3. 作为玩家,参数越界(UI 范围)在发帧前被拒,不写垃圾进 blob。
4. 作为玩家,断电丢失/`config save --yes` 固化语义与既有命令一致。

## Implementation Decisions

- 块布局(实测):byte0=type;bytes1..10=bind(type,filter,scale,params×5,border);bytes10..20=10 参数,其中 params[10..14] 五字节按模式解释:Normal(start,end)、Racing(start,damping,out…)、Recoil(start,startForce,strength,freq,out)、Sniper(start,stroke,resistance,0,out)、Lock(pos,255,1,0,0)、Vibration(stroke,freq,1,90,0)+bind(type2,filter=block,scale,params=stroke,1,1,freq,0)。
- UI 范围校验:Racing/Recoil/Sniper start 0–192、其余 1–255;Lock pos 20–200;Vibration scale 0–200、block 1–255、stroke 1–200、freq 1–255。
- 菜单预设字节照抄实测表;**尾 4 字节(bytes 16..19)实测未记录,预设填 0 并在文档/verified.md 标注待实机补全**(用屏幕菜单设置后 dump 可补)。
- trigger kind 字节(blob 123/130)保持不动——实测证明 adapter 块激活不需要它置 1。
- 诚实边界:`IsSupportTriggerVibration` 对 k2 为 false,Apex 4 扳机物理效果未证实;实现的是 profile 级写入(与 pad 自身"Trig mode"屏幕菜单同路径),物理生效与否记 verified.md 待实机裁决。

## Testing Decisions

金样本:文档实测的 6 组菜单预设字节(0..16 段);往返:from_blob→write_into 不改字节;单侧编辑只动该侧 20 字节;越界/未知 type 返回错误不 panic;CLI 走 FakeTransport。实机项(物理效果、菜单预设尾字节)记 verified.md。

## Out of Scope

- `A5 30 06` 直发命令族(Linux/DInput 未验证,Vibration 模式直发实测无效只能走 profile——本 spec 恰好只走 profile)。
- 触发电机区(154..182)、auto-trigger 预设区的解释。

## Further Notes

事实速查:impl-notes/06-led-config-blob.md §3、materials/…/protocol.md §4 L100–L139。
