# MVP 实机验收 runbook(工单 14)

把 spec 的 5 条 MVP 验收标准逐条拆成可勾选的步骤。手柄插上后照着
从上往下跑,每勾一项就在 [`verified.md`](verified.md) 的待验总览表
对应行(括号里的编号)填模式/固件版本/结果,并在文末对应详节追加
一行记录。**没做过的项不要打勾、不要填结果**——这份清单的价值就是
诚实。

前置事实(当前版本的已知边界,跑之前先知道):

- **CLI 与守护进程互斥**:`lfd-stationctl` 的配置命令直连设备,与常驻的
  `lfd-stationd` 服务通过 flock 属主仲裁互斥(机制见
  [arbitration.md](arbitration.md))。跑 `lfd-stationctl info/led/config…`
  前先 `systemctl --user stop lfd-stationd`,做完再
  `systemctl --user start lfd-stationd`(下面各节已按此编排)。
- 本 runbook 按顺序编排:**验收 1 需要服务在跑;验收 2–4 需要服务
  停着;验收 5 需要服务在跑**。
- 验收 4 的字节比对期间**不要执行 `lfd-stationctl config save`**(flash
  保存会改写 blob 的 dataVersion 两字节,`cmp` 会差这 2 字节);
  灯效断电保持(C8)安排在验收 4 之后。

## 准备(验收 0)

- [x] 构建与安装:`cargo install --path lfd-stationd --path lfd-stationctl`
      (或 `cargo build --release` 后自行放置两个二进制),然后
      `lfd-stationctl install`,按输出执行 root 两步(fish 命令在输出里,
      亦见 [README](../README.md) 安装节)
- [x] 服务在跑:`systemctl --user status lfd-stationd` 显示 active(running),
      journal 有"等待 Flydigi Apex 4"字样
- [x] `getfacl /dev/uhid` 显示当前用户有 ACL(uaccess 已命中;装完
      规则不重启机器即生效)([A2](verified.md#master))
- [x] 排障工具就位:`sudo pacman -S evtest`(evtest;Arch)
- [x] 记录固件版本:插上手柄后 `lfd-stationctl info` 抄下固件版本,回填
      verified.md 总览表的"固件版本"列(所有行共用)
- [x] **出厂基线**:在对设备做任何 led/config 写入**之前**,
      `lfd-stationctl config dump 0 ~/lfd-factory-baseline.ap4dump`
      留作恢复出厂的基线(验收 4 的 `--factory` 依赖它)

## 验收 1:USB 插入 → 服务自启 → Steam 识别虚拟 DualSense Edge,陀螺仪/背键可用

对应 spec 验收 1;待验行
[A1–A5 / R1 / R2 / R5](verified.md#acc1)。

- [ ] 插上 USB-C 线:`journalctl --user -u lfd-stationd -f` 出现
      "找到 Apex 4 vendor 接口 /hidrawN,虚拟 DualSense Edge 已创建",
      且**只出现一次**(上电静默窗口不误报、不重复建设备)([A3](verified.md#acc1)、L5)
- [ ] 内核接管确认:`evtest` 列表出现新的 Sony Interactive
      Entertainment Wireless Controller(DualSense Edge)事件节点;
      逐项验证按键/hat/摇杆/线性扳机/Home(Home 表现为 PS 键)
      事件正确(R1)
- [ ] Steam 识别:**重启 Steam**(让 environment.d 的 SDL 隐身对
      之后启动的进程生效)→ 设置 → 控制器:出现 DualSense Edge;
      设备列表/游戏内**只有一个手柄**(SDL2/SDL3 无双重输入)(A3、A4)
- [ ] 陀螺仪:Steam 控制器布局里把"陀螺仪"行为设为**如同鼠标转动**
      (gyro-to-mouse),转动手柄光标跟随;有原生 DS 六轴支持的游戏
      内陀螺仪可用(R2)
- [ ] 背键:Steam 布局里给 **P1–P4**(左/右背键与左/右 fn)各绑定
      一个功能(如键盘键),按 M1–M4 逐个验证独立触发、不串键;
      evtest 里四键独立可辨(R5)
- [ ] (可选,加分)2.4G 底座连接:换底座插入,重复上面的 evtest/
      Steam 步骤;`lfd-stationctl info` 连接类型显示"2.4G 底座 (0)"(A6)

## 验收 2:`lfd-stationctl info` 字段正确

对应 spec 验收 2;待验行 [C1](verified.md#acc2)。先
`systemctl --user stop lfd-stationd`。

- [x] `lfd-stationctl info` 输出七项字段且语义正确:设备类型 = Apex 4 (84)、
      MAC、固件版本(6.8.x)、电量 n/5 **等级**(充电中时不显示
      百分比)、CPU = wch ch573 (2)、连接类型 = **有线 (1)**、
      传感器类型(C1)
- [x] 字段与实际核对:有线时连接=1;(若做了底座)底座时连接=0(C1、A6)
- [ ] 异常路径:拔掉手柄跑 `lfd-stationctl info`,得到一句话退出
      (无堆栈、无重试);跑第二个 `lfd-stationctl` 与服务并存时提示
      "设备由 lfd-stationd 持有"一句话退出(仲裁行为)

## 验收 3:`lfd-stationctl led` 即时生效且断电保持

对应 spec 验收 3;待验行 [C4 / C8](verified.md#acc3)。服务保持停止
(CLI 直连)。

- [x] `lfd-stationctl led on #ff0033`:灯效**立即**变为指定常色(C4)
- [ ] 逐个预设:`lfd-stationctl led rainbow`、`led breath #00ff00`、
      `led gradient #ff0000 #0000ff`、`led off`、`led default`,
      各自立即生效;`led --help` 参数(--speed/--brightness/--slot)
      行为符合预期(C4)
- [ ] 断电丢失(预期行为,先验证"不保存即丢"):`lfd-stationctl led
      breath #00ffff` 后**不**保存,手柄关机再开机(或拔线重插),
      灯效回退到之前状态(C8 前半)
- [ ] flash 保存后保持:`lfd-stationctl led breath #00ffff` →
      `lfd-stationctl config save --yes`(二次确认提示应出现)→ 手柄
      关机再开机 → 灯效保持(C8 后半)
- [x] 震动顺检:`lfd-stationctl rumble 200 40`,左右马达按不同强度震一下
      后停(C2;与验收 5 的"无残留"互为印证)

## 验收 4:config dump/restore 字节往返一致、恢复出厂可用

对应 spec 验收 4;待验行 [C7 / C10](verified.md#acc4)。服务保持停止;
**本节全程不执行 `config save`**。

- [ ] 读稳定性:`lfd-stationctl config dump 0 a.ap4dump` 再跑一次存
      b.ap4dump,`cmp a.ap4dump b.ap4dump` 一致(不一致时记录差异
      字节,加入 dump-format.md 的忽略清单再继续)(C6)
- [ ] 门禁:`lfd-stationctl config restore a.ap4dump`(不带 --yes)只打印
      与当前配置的 diff,不写入(C7)
- [ ] 往返(核心):先用 `lfd-stationctl led on #0000ff` 改掉 LED blob →
      `lfd-stationctl config restore --yes a.ap4dump` → `lfd-stationctl config
      dump 0 c.ap4dump` → `cmp a.ap4dump c.ap4dump` **逐字节一致**
      (790B config + 500B LED)(C7)
- [ ] 恢复出厂(基线回写):`lfd-stationctl config restore --factory
      ~/lfd-factory-baseline.ap4dump --yes` → dump 出
      d.ap4dump → `cmp` 与基线一致(C10)
- [ ] 无基线的报错路径:`lfd-stationctl config restore --factory
      /不存在的文件` 得到一句人话报错(指明先 dump 基线)(C10)
- [ ] (可选,工单 13)真实 `.fdgprofile` 样本:
      `lfd-stationctl config import-fdg <样本>` → `export-fdg` 回去
      `cmp` 一致;restore 效果在游戏/灯效上肉眼核对(F1)

## 验收 5:睡眠唤醒/拔插/开关机自恢复、无残留

对应 spec 验收 5;待验行 [L1–L8](verified.md#acc5)。先
`systemctl --user start lfd-stationd` 恢复服务。

- [ ] 睡眠→唤醒:`systemctl suspend` → 唤醒后 evtest/游戏里陀螺仪、
      背键、震动继续工作;journal 无误报刷屏(L1)
- [ ] USB 拔插 ≥5 次:每次 journal 出现"找到/会话结束"成对;结束后
      `ls /dev/hidraw*` 与 evdev 无残留失效虚拟设备(L2)
- [ ] 手柄开关机 ≥5 次(长按电源键):每次自动恢复(L3)
- [ ] 无残留震动:游戏震动中依次——拔线、开关机、
      `systemctl --user stop lfd-stationd`——手柄马达**立即**停(L4)
- [ ] SIGTERM 干净退出:stop 后 `systemctl --user show lfd-stationd -p
      ExecMainStatus` 为 0,journal 出现"已退出(震动已清零、虚拟
      设备已销毁)";随后 `systemctl --user start lfd-stationd` 恢复工作(L8)
- [ ] 空转稳定:拔掉手柄放置 ≥10 分钟,进程稳定空转、journal 无
      刷屏、内存无增长(L6)
- [ ] `--no-hide` 调试路径:`lfd-stationd --no-hide`(先 stop 服务)→
      重启 Steam → 物理手柄重新可见;`systemctl --user start lfd-stationd`
      后隐身自愈写回(A5)

## 收尾

- [ ] 全部完成后,把 [verified.md](verified.md#master) 总览表的
      模式/固件版本/结果三列逐行回填(异常结果同样如实记),并在
      各详节追加带日期的记录行
- [ ] 实测推翻实现假设的项(如 roll 符号、F2 读写方向、`05 50 02`
      应答形状、冻结值中性化),回到对应工单/代码修订,不留在
      清单里装作通过
