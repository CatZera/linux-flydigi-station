# Spec: M4-5 配置档管理 —— 槽位标题、切换、每游戏绑定

Status: ready-for-agent
来源:PROMPT M4 "每游戏配置档";槽位事实来自实测文档。

## Problem Statement

手柄有 8 个配置槽(0–3 手柄档、4–7 NS 档),我想给每档起名(如"FPS""赛车")、随时切换、并且启动游戏时自动切到对应档——像空间站的每游戏配置。

## Solution

- **协议层**:config blob 770..789 的槽位标题(UTF-16LE,20B)编解码;激活槽切换命令 `05 50 05 <slot>`(实测 0→1→0 验证过);当前槽查询 `05 EB A0`(r[3]=slot,**游标语义:仅在一连串读之前可信**,文档实测)。
- **CLI**:`config title [get|set]`、`config use <slot>`(切换激活档)、`config list`(遍历 0–7 槽 dump 标题列表)。
- **每游戏绑定(后期,面板/守护进程)**:Steam appid → 槽位的映射表 + 游戏启动钩子;依赖 M4-3 socket,另立工单。

## User Stories

1. 作为玩家,`config title set 0 "FPS"` 给槽 0 改名,手柄屏幕/面板显示新名。
2. 作为玩家,`config use 1` 立即切到槽 1,手柄按新配置工作(灯效/映射全跟)。
3. 作为玩家,`config list` 看到 8 个槽的标题与当前激活标记。
4. 作为玩家,标题修改走既有 diff+--yes+断电文案纪律。
5. (后期)作为玩家,在面板把某 Steam 游戏绑定某槽,游戏启动自动切换。

## Implementation Decisions

- 标题编解码进 protocol crate 新模块 profile(与 keymap/macros 同纪律:持整份 blob、to_blob 保留其余字节);UTF-16LE 截断到 20B(10 个 UCS-2 码元),非法/截断策略成文。
- `config use` 走 transact(`05 50 05` 在已知回显族?查笔记:ack `r[15]=50`;若不在 byte-15 集合则走 payload-echo 路径,实现时按 09 号工单的机制)。
- `config list` 顺序读 8 槽(每槽 79+50 parcel),注意"LED 读后同 id config 读"陷阱的读序纪律。
- 每游戏绑定不在本 spec 实现,只留接口说明。

## Testing Decisions

标题:UTF-16LE 金样本(ASCII/中文/截断到 10 码元/往返保留);切换/查询帧走 FakeTransport 金样本;游标语义 caveat 写进模块文档与 CLI 输出。实机(切换体感、标题上屏)记 verified.md。

## Out of Scope

- Steam 启动钩子与 appid 映射(M4-3 面板期);NS 模式的语义解释;槽位互拷贝。

## Further Notes

- 事实:protocol.md §3 命令表(Switch active config / Current config slot 行)、impl-notes 06 §3.2 尾部(770..789 标题)。
