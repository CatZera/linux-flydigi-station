# 03: 面板首测修复包(2026-11-04 实机首测发现)

**What to build:** 三个问题的修复 + 前端整体打磨(用户将在新对话主导前端修改,本票记录事实与最小修复项)。

**Blocked by:** None

**Status:** ready-for-agent

## 首测事实(2026-11-04,面板在线,固件 6.8.3.6)

- [x] 灯效/震动经 socket 控制 ✅(免停服架构实战通过;中继 497-499Hz 全程不受扰)
- [x] **W1 udev XInput 权限(根因已定位,已打系统绷带待正式修复)**:LCD 上传切 XInput 后 daemon 打开 /dev/bus/usb/ 节点 EACCES——72-lfd-stationd.rules 只授权 hidraw/uhid/DInput,未覆盖 045e:028e 的 usb 设备节点。绷带:/etc/udev/rules.d/72-lfd-stationd-xinput.rules(SUBSYSTEM=="usb", ATTRS{idVendor}=="045e", ATTRS{idProduct}=="028e", ATTRS{manufacturer}=="Flydigi", TAG+="uaccess")。**正式修复**:把该行并入 assets/72-lfd-stationd.rules 资产与金样本测试;注意 udev 只认 *.rules 不认 *.conf(踩过的坑)
- [ ] **W2 LCD 上传卡死在 packet 0(真 bug,假固件未暴露)**:权限修复后上传走到 uploading/frame1/packet0 后无限挂起(>50s 无超时、无报错、lcd_status 不再推进)。之前进 needs_replug 的报错路径正常。嫌疑:①IN ep1(0x81)URB 读未收到/未解析出 start 应答(5A A5 D0 在 64B 输入报文 r[14])——**首次真实读取 ep1**(switch 脚本只写过 OUT);②真实报文布局与金样本偏移不符;③pad 是否需要先收 LED 激活才推输入流(xpad 会发激活序列)。修复建议:先做 usbfs 原始抓取(dump ep1 前 N 个 64B 报文 hex,对照 §2 框架)再对状态机加:start 应答超时上抛、逐包进度如实上报、卡死可取消(socket 加 lcd_cancel)
- [x] **W3 状态卡不显示"为什么不在位"**:device_present=false 时只有"等待设备"——应同时查 lcd_status(needs_replug)与 USB 是否存在 045e:028e,提示"手柄在 XInput 模式/上传中断需重置"并给一键切回(socket 需增 mode 命令,daemon 侧复用 CLI 的 mode 机器)
- [ ] 前端样式/交互打磨(用户新对话主导:具体诉求待收集)

## Comments

- 2026-11-04 W1:规则并入 assets/72-lfd-stationd.rules + 金样本测试(分支 ticket/m4web-03-w1-udev-xinput,测试 474 个通过);实机绷带可删除
- 2026-11-04 W2 加固:超时上抛/逐包进度/lcd_cancel/ep1 dump 已 landed(分支 ticket/m4web-03-w2-lcd-upload,测试 474→483);根因待实机 LFD_LCD_DUMP_EP1 抓取后第二轮。代码侧佐证:write_and_wait 旧实现按报文逐条跳过无关帧、单次 read 期限只覆盖一次读——>50s 无超时无报错 ⇒ ep1 必有数据流且 parse_screen_reply 从未命中,嫌疑③"pad 完全静默不推流"基本排除(静默会在 2s 触发 read_urb 超时报错);是"应答没来"(①)还是"应答在但偏移不符"(②)待 dump 判定
- 2026-11-04 W3 落地(分支 ticket/m4web-03-w3-status-mode,测试 483→495,三关全绿):mode 机器(PadMode/detect_mode/ModeWait/run_mode_dinput)自 CLI 下沉到 lfd-stationd::mode,CLI 按原路径 re-export、tests/mode.rs 13 个零改动通过;socket 新增 mode 命令族(查询三态+reason/can_switch_back/mode dinput 走 A5 17;mode xinput 人话拒绝指路 CLI);面板状态卡 device_present=false 时经 /api/mode 显示原因(XInput 一键切回/上传中断提示拔插/真不在位),按钮进行中禁用、结果人话。实机待验:①面板显示手柄手动切到 XInput 后状态卡出"切回 DInput"按钮;②点按钮后手柄重枚举回 DInput、状态卡自动变"手柄在线";③LCD 上传中状态卡不出现切回按钮;④needs_replug 终态时状态卡提示拔插且无按钮
- 2026-11-04 前端重设计(用户主导会话,对应末行"前端样式/交互打磨",commit f8a5de0):空间站式暗色重做 page.html。品牌色型取自安装包解包实证(materials/ss-extract,900+ PNG 与壁纸 zip:品牌蓝 #3890F8/近黑亮度分层 #0b0c10·#16181d·#20232b/大圆角卡);签名元素=中继链路条(物理手柄→lfd-stationd→虚拟 DualSense Edge,relay Hz 为屏上最大数字,在线脉冲由 CSS :has 驱动)。JS 零改动(逐字节同前),契约 495 全绿,inspect --app 三场景×三宽度 0 FAIL 0 WARN。末行保持未勾:样式迭代继续由用户主导
