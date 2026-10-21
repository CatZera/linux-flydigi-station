# Spec: M4-4 LCD 小面板 —— 壁纸/动画上传与屏幕设置

Status: ready-for-agent
来源:用户需求(飞智空间站前端的"调整小面板壁纸");PROMPT M4 "LCD 上传";协议事实 mac protocol.md §6(逐字实测)。

## Problem Statement

我想在 Linux 上给 Apex 4 的小 LCD(160×80)换壁纸/动画(GIF)、开关状态栏、调屏幕睡眠,像空间站那样。

## Solution

三段:

1. **图像转换层(纯离线)**:PNG/静态图 → 单帧 LVGL bin;GIF → 多帧序列。格式:4B 头(cf=4|w<<10|h<<21,LE)+ 160×80 RGB565 **大端**,量化 R/8+0.5、G/4+0.5、B/8+0.5;帧延时取 GIF centisecond。
2. **XInput 上传通道**:上传只在有线 XInput 可用(DInput 是砖路:进上传模式后 NAK,恢复=拔电,**实现绝不发 DInput 版 start**)。守护进程编排:①DInput 通道发 `05 ED` 切 XInput → ②重枚举为 045e:028e,usbfs detach xpad、interface 0 建立传输(切换脚本已验证的路径)→ ③逐帧 `A5 D0` start → `A5 D1`×985(26B/包,ret=1 重发)→ `A5 D2` end;全部帧后 `A5 D3` EndAll(固件以 **D2** 应答,已知 quirk)→ ④发 `A5 17` 切回 DInput → 中继自动恢复。上传期间中继暂停(每帧 ~4.5s,35 帧 GIF ≈2.6 分钟,UI 必须显示进度与"手柄不可用"状态)。
3. **屏幕设置(DInput 通道,常规命令)**:状态栏开关(`05 F2 02/03` 族)、屏幕睡眠(读 `A5 30 04`/写 `05` 对应 DInput 形态)。

## User Stories

1. 作为用户,我在面板上传一张 PNG,它变成 160×80 单帧壁纸显示在手柄屏上。
2. 作为用户,我上传一个 GIF(≤35 帧),手柄屏播放动画,帧率按 GIF 延时。
3. 作为用户,上传过程面板显示进度(帧 x/N、包 y/985),期间明确提示"手柄暂时离线,游戏输入暂停"。
4. 作为用户,上传失败/中途拔线时,流程能重试或安全退回 DInput,不需要拔电救砖(唯一禁止路径:DInput 上传,实现不得使用)。
5. 作为用户,我能在面板开关状态栏、调屏幕睡眠时间。
6. 作为开发者,图像转换是纯函数金样本测试(头/量化/大端/延时),上传编解码与 usbfs 传输分层可独立测试。

## Implementation Decisions

- 新 crate `lfd-station-screen`(图像转换 + 帧打包),依赖 image crate(解码/缩放),不进 protocol crate。
- 上传状态机放守护进程(M4-3 的 socket 扩一条 `lcd upload` 命令,带进度事件);usbfs 层复用/提取切换脚本的 ioctl 封装(它已在调研仓库验证过,搬进 lfd-stationd 的独立模块)。
- XInput 帧编解码(A5 D0/D1/D2/D3 + CRC=sum(bytes 1..n-2))进 protocol crate(纯函数)。
- period 字节照 Space Station 3.4 硬编码 02(SS4 语义为 100ms 单位;实测按 3.4)。
- 屏幕设置命令族并入现有 CLI(`lfd-stationctl screen status-bar/sleep`)。

## Testing Decisions

转换层:金样本(头字节 `04 80 02 0A`、量化边界、RGB565 大端、GIF 帧延时/上限 35)。XInput 帧编码:逐字节金样本。上传状态机:假 usbfs 传输(注入包级成功/ret=1 重发/超时),断言序列与退回路径;**"绝不发 DInput 版 start"有守卫测试**。实机(壁纸真机显示、砖路回避、断电语义)记 verified.md。

## Out of Scope

- 从手柄读回当前动画(协议无此能力);LCD 固件升级;`5A A5` 新方言;每游戏壁纸。
- M4-3 面板的壁纸 UI 卡片(另票,依赖本 spec 的 socket 命令)。

## Further Notes

- 事实速查:protocol.md §6(逐字)、§7(新方言,不碰);impl-notes 07 §"DInput 屏幕上传是砖路"。
- 切换脚本:/home/pigsy/data/projects/active/flydigi/switch-to-dinput.py(usbfs detach+URB 先例,已实机验证)。
