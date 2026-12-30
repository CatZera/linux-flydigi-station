# lfd-stationd

**Flydigi Apex 4(飞智八爪鱼4)Linux 统一支持套件** —— 输入增强 + 配置管理,一个 Rust workspace 搞定:

- **`lfd-stationd` 守护进程**:把 Apex 4 的陀螺仪/背键/双马达震动中继成虚拟
  DualSense Edge(内核 `hid-playstation` 接管,Steam 按原生 PS5 手柄识别),
  默认对 SDL 游戏隐藏物理手柄(无双重输入),插上 USB 即自动工作。
- **`lfd-stationctl` CLI**:设备信息/电量、震动测试、灯效、睡眠时间;配置档
  (790B config blob + 500B LED blob)的备份/恢复/恢复出厂,以及与
  Windows/mac 社区的 `.fdgprofile` 互导。
- **`lfd-station-web` Web 面板(可选)**:浏览器里的离线空间站控制台（双主题：旗舰暗钛 / Linux 极客 TUI）——总览与 8 槽配置档、RGB/震动/休眠/握把缩放、按键与背键、6 模式 ForceAdapt 力反馈扳机、宏编辑器、双摇杆 60 Hz 实时圆度雷达与贝塞尔曲线、6 轴陀螺仪地平线、实时测试与 32B Wire Hex 监视器、LCD 160×80 PNG/GIF 壁纸动画上传、以及社区反馈与一键诊断；命令经守护进程 socket 执行（亚毫秒级响应），无需停服务（默认只绑 `127.0.0.1`）。

作为飞智空间站 + 驱动的 Linux 开源替代(MIT)。

**Flydigi Apex 4 unified support suite for Linux** — one Rust workspace:

- **`lfd-stationd` daemon**: relays the pad's gyro / back buttons / dual-motor
  rumble into a virtual DualSense Edge (taken over by the kernel's
  `hid-playstation`, so Steam treats it as a native PS5 pad), hides the
  physical pad from SDL games by default (no double input), and works
  automatically once plugged in over USB.
- **`lfd-stationctl` CLI**: device info / battery, rumble test, LED effects,
  sleep timer; profile backup / restore / factory reset (790-byte config
  blob + 500-byte LED blob), plus `.fdgprofile` interop with the
  Windows/mac community.
- **`lfd-station-web` web panel (optional)**: a fully offline browser console
  (dual themes: Flagship Titanium & Linux Geek TUI) — overview & 8-slot profile
  manager, RGB/rumble/sleep/grip vibration, buttons & M1–M4 paddles, 6-mode
  ForceAdapt triggers, macro timeline editor, dual-stick 60 Hz circularity radar
  & Bezier curves, 6-axis gyro horizon, live input & 32-byte wire hex inspector,
  160×80 LCD PNG/GIF uploader, and community issue diagnostics; commands go
  through the daemon's Unix socket (sub-millisecond RTT, binds `127.0.0.1` only).

An open-source (MIT) Linux replacement for the Flydigi Space Station + driver.

## 状态 / Status

中文:**已在真实硬件（Flydigi Apex 4，有线，固件 `6.8.3.6`，Arch Linux）完成全栈实机验证**——包括 500 Hz 虚拟 DualSense Edge 中继、6 轴 IMU、8 槽读写与激活切换、`05 50 02/03` Flash 保存、`05 F5 01` 子模组版本、RGB/震动/休眠、改键/6 模式 ForceAdapt/宏/摇杆/体感/握把震动往返、`.fdgprofile` 互导、USB `XInput ↔ DInput` 双向模式切换、以及普通用户免 root 的 LCD 160×80 PNG（~6.7s）与 3 帧 GIF（~15.5s）小屏上传。完整逐项实机验证表与尚待覆盖项（如 2.4G 底座、长时拔插循环）如实记于 [docs/verified.md](docs/verified.md)，验收 runbook 见 [docs/acceptance.md](docs/acceptance.md)。

欢迎在 [GitHub Issues](https://github.com/CatZera/linux-flydigi-station/issues) 反馈问题、提交不同固件/底座的实机报告或提出新功能建议！

English:**Full-stack hardware-verified on a real Flydigi Apex 4 (wired, firmware `6.8.3.6`, Arch Linux)** — including 500 Hz virtual DualSense Edge relay, 6-axis IMU, 8-slot profile listing & switching, `05 50 02/03` flash save, `05 F5 01` module versions, RGB/rumble/sleep, keymap/6-mode ForceAdapt/macros/stick/motion/grip vibration round-trips, `.fdgprofile` import/export, bidirectional USB `XInput ↔ DInput` switching, and unprivileged 160×80 LCD PNG (~6.7s) & 3-frame GIF (~15.5s) uploads. See [docs/verified.md](docs/verified.md) for the exact per-command verification log (and remaining items such as 2.4 GHz dock testing), and [docs/acceptance.md](docs/acceptance.md) for the acceptance runbook.

Bug reports, hardware/firmware compatibility reports, and feature requests are very welcome at [GitHub Issues](https://github.com/CatZera/linux-flydigi-station/issues)!

- 需求 spec:`.scratch/mvp/spec.md`
- 配置档备份格式:`docs/dump-format.md`;`lfd-stationctl config import-fdg` /
  `export-fdg` 与 `.fdgprofile`(原始 config blob)互导,纯文件转换;
  限制:`.fdgprofile` 不含灯效数据,导入生成的备份档 LED 段为出厂默认
  渐变,且仅支持 Apex 4 的配置档(其他飞智型号未验证)
- CLI 与守护进程的设备属主仲裁:`docs/arbitration.md`
- 协议参考:Apex 4 报文/命令/校准常数均已在真实硬件上测得,详见仓库
  `AGENTS.md` 指向的调研材料
- 蓝牙不投入:该通路无 vendor 接口、仅输入变化时发包,协议死路
  (mac 与 apex4-linux 双方实测确认)

## 安装(一次装好,永久生效)

前置:Linux + uhid + systemd 用户会话(Arch 主力验证;fish 示例)。

```fish
cargo install --path lfd-stationd --path lfd-stationctl   # 或自行放置两个二进制
lfd-stationctl install                               # 用户侧 + 打印 root 步骤

# root 步骤(fish;lfd-stationctl install 的输出里带具体路径)
sudo cp ~/.local/share/lfd-stationd/72-lfd-stationd.rules /etc/udev/rules.d/; and sudo udevadm control --reload; and sudo udevadm trigger --subsystem-match=input --subsystem-match=hidraw --subsystem-match=misc
sudo modprobe uhid; and echo uhid | sudo tee /etc/modules-load.d/uhid.conf
```

`lfd-stationctl install` 自动落位用户侧文件(systemd 用户服务 `lfd-stationd.service`、
environment.d 的 SDL 隐身配置、udev 规则副本),需要 root 的只有上面
两步(udev 规则 + uhid 模块加载)。装好后插上 USB 线即自动工作(服务
不等手柄)。

- **服务名 `lfd-stationd`、规则名 `72-lfd-stationd.rules` 是固定互指的**,不要改名:
  `systemctl --user enable lfd-stationd` 依赖单元名,规则编号 72 < 73 是有意
  的(`uaccess` tag 由 systemd 自己的 `73-seat-late.rules` 消费,编号
  `99-` 的规则等于静默无效)。
- **升级幂等**:升级 = `cargo install --path …` 后**再跑一次**
  `lfd-stationctl install`——用户侧文件同名覆盖、不产生副本,udev 规则与
  授权不受影响;然后 `systemctl --user restart lfd-stationd` 换上新二进制。
- 默认对 SDL 游戏隐藏物理手柄(只看到虚拟 DualSense Edge,无双重输入;
  environment.d 只对之后启动的进程生效,**Steam 需重启**)。调试物理
  手柄本体时用 `lfd-stationd --no-hide` 启动一次撤销隐身,重启服务即恢复。

### Web 面板(可选)

守护进程在跑时,面板是浏览器里的控制台(像 AriaNG 之于 Aria2):

```fish
cargo install --path lfd-station-web    # 或自行放置二进制
lfd-station-web                          # 前台跑;浏览器打开 127.0.0.1:19830
```

- 页面:手柄状态卡(在位/连接/电量(6=充电)/固件/报文率/IMU 流,每 2 秒
  自动刷新)、灯效控制(预设 on/breath/gradient/rainbow/off/default + 颜色 +
  速度/亮度)、震动测试、屏幕壁纸/动画(LCD)卡与屏幕设置卡。守护进程不在
  显示"等待守护进程"、手柄不在显示"等待设备",插回自动恢复,不报错刷屏。
- LCD 卡:选择 PNG/静态图(单帧壁纸)或 GIF(≤35 帧循环动画,帧率按 GIF
  延时)点"上传到屏幕";进度条按帧/包实时推进(轮询 lcd_status),上传期间
  明确提示**手柄暂时离线、游戏输入暂停**(每帧约 4.5 秒,35 帧 GIF 约 2.6
  分钟);失败自动切回 DInput 可直接重试,提示需要拔插时插拔一次手柄即恢复
  (无需断电)。屏幕设置卡:睡眠时间(分钟)——同一命令在文档里兼称"手柄
  睡眠/屏幕睡眠",按同一设置处理,与 `lfd-stationctl sleep` 等价
  (docs/verified.md U6)。屏幕状态栏开关因协议语义冲突未实现(U7,待实机裁决)。
- 命令经守护进程的 Unix socket 执行(共享设备属主)——**无需停服务,
  中继不被打断**;页面离线可用(单文件内嵌,无任何外链资源)。上传的图像
  文件先落到 web 后端的临时目录、转换与上传都在守护进程内完成,应答后
  临时文件即清理。
- 安全默认:无鉴权,只绑 `127.0.0.1:19830`;`--addr`/`--port` 可改,但
  非 loopback 地址必须显式加 `--allow-non-loopback` 才会启动,否则启动即拒。
- 终端一行版同一条链路:`lfd-stationctl status`(见使用表)。

## 使用

服务管理:

```fish
systemctl --user status lfd-stationd        # 状态(active (running) = 正常)
systemctl --user restart lfd-stationd       # 重启(升级/改隐身后)
journalctl --user -u lfd-stationd -f        # 跟日志:插入/会话/错误一句一条
```

**注意:CLI 与守护进程互斥。** `lfd-stationctl` 的配置命令直连设备,而常驻
的 `lfd-stationd` 持有设备属主(flock 仲裁,见 `docs/arbitration.md`)。跑
`lfd-stationctl` 前先 `systemctl --user stop lfd-stationd`,做完再 start。

子命令(危险操作在帮助与执行时都有分级提示;`lfd-stationctl --help` /
各子命令 `--help` 有完整用法):

| 命令 | 作用 | 安全级 |
|---|---|---|
| `lfd-stationctl info` | 设备信息:型号(84=Apex 4)/MAC/固件/电量(0–5 级,6=充电,不是百分比)/CPU/连接类型(0=底座,1=有线)/传感器 | 安全 |
| `lfd-stationctl status` | 守护进程状态一行版:在位/连接/电量/固件/报文率/IMU(经 daemon socket,不直连设备,守护进程在跑即可) | 安全 |
| `lfd-stationctl rumble <左> <右>` | 震动测试:左右马达各按 0–255 强度震一下 | 安全 |
| `lfd-stationctl sleep [分钟]` | 查询/设置自动睡眠时间(0–255 分钟;省略参数 = 查询)。同一命令在文档里兼称"手柄睡眠/屏幕睡眠"(手柄整体休眠、屏幕随之),按同一设置处理(裁决见 `docs/verified.md` U6) | 安全 |
| `lfd-stationctl led <预设> [颜色…] [--speed 0-100] [--brightness 0-100] [--slot 0-3]` | 灯效:on/breath/gradient/rainbow/off/default,写入立即生效;断电保持需另做 flash 保存 | 安全 |
| `lfd-stationctl config dump [槽位] [文件]` | 导出配置档备份:790B config blob + 500B LED blob + 元数据(`docs/dump-format.md`);槽位 0–3 = 手柄配置档、4–7 = NS 模式,默认 0。**拿到新手柄先 dump 一份留作出厂基线** | 纯读 |
| `lfd-stationctl config restore [--factory] <文件> [--slot 0-7] [--yes]` | 恢复配置:先 diff 当前与备份,`--yes` 才写入;`--factory` = 出厂基线回写(k2 无设备端恢复出厂命令,基线自备) | 需确认 |
| `lfd-stationctl config save [--slot 0-7] [--yes]` | 保存到 flash:断电保持;不保存则断电丢失(`--yes` 是第二道确认) | 二次确认 |
| `lfd-stationctl config title get [槽]` | 读配置档标题(blob 770..789,UTF-16LE,≤10 码元;缺省槽 0) | 纯读 |
| `lfd-stationctl config title set <槽> <名> [--yes]` | 改配置档标题:先 diff,`--yes` 才写;只动标题 20 字节,断电丢失需另 `config save`;超 10 码元(emoji 占 2)前置拒绝 | 需确认 |
| `lfd-stationctl config use <槽>` | 切换激活配置档(`05 50 05`):灯效/映射立即跟随;即时生效、不涉及 blob 写、无需 save;该槽若有未保存修改以 flash 内容为准(保守口径) | 即时 |
| `lfd-stationctl config list` | 列出 8 槽标题 + 当前激活标记(激活槽查询最先发,枚举后自动重发恢复;只读 config 不读 LED) | 纯读 |
| `lfd-stationctl config import-fdg <.fdgprofile> [槽位] [输出]` | 社区配置档导入(原始 config blob → 可 restore 的 `.ap4dump`);纯文件转换,不连设备 | 纯文件 |
| `lfd-stationctl config export-fdg <.ap4dump> [输出]` | 社区配置档导出(`.fdgprofile` 与 mac/Windows 空间站格式互认) | 纯文件 |
| `lfd-stationd [--no-hide]` | 守护进程(通常由服务拉起);`--no-hide` 不隐藏物理手柄 | — |

排障见下节;验收 runbook 见 `docs/acceptance.md`。

## 排障

- **无权限(EACCES / Permission denied,读 hidraw 或开 /dev/uhid 失败)**:
  udev 规则未装或未生效。跑 `lfd-stationctl install` 并执行打印的 root 两步;
  验证:`getfacl /dev/uhid` 应看到当前用户的 ACL。规则文件必须是
  `/etc/udev/rules.d/72-lfd-stationd.rules`(编号 ≥ 73 会晚于
  `73-seat-late.rules`,等于静默无效,症状像权限 bug)。
- **服务未起**:先看 `journalctl --user -u lfd-stationd -b`。服务
  `Restart=always`,反复重启通常是二进制路径变了(升级后重跑
  `lfd-stationctl install` 修正 `ExecStart`)或设备属主被占(见下条)。
- **`lfd-stationctl` 提示"设备由 lfd-stationd 持有"**:这是设计行为(CLI 与守护
  进程 flock 仲裁,不并发抢命令通道)。`systemctl --user stop lfd-stationd`
  后再跑 CLI,做完 start 回来;机制细节见 `docs/arbitration.md`。
- **Steam 双输入(游戏里看到两个手柄)**:SDL 隐身只对**之后启动**的
  进程生效——重启 Steam。若用 `--no-hide` 调试过,重启服务即可恢复
  隐身(默认启动自愈写回 hint)。
- **手柄不被发现(插上没反应)**:确认手柄处于 **DInput 模式**
  (`lsusb` 应见 `04b4:2412`;XInput 模式 `045e:028e` 不被本项目使用,
  切回 DInput)。发现不靠名字(四接口同 VID:PID、产品字符串随有线/
  底座不同),靠报表描述符前缀 `06 a0 ff`——journal 一句一条,照着
  `journalctl --user -u lfd-stationd -f` 看即可。虚拟手柄的陀螺仪/触摸板
  子设备无权限也属规则覆盖范围(规则第三行授权虚拟 DS 子设备)。

## License

MIT(移植参考代码的 attribution 见 [NOTICE](NOTICE))。

---

# English

## Install (once, permanent)

Prerequisites: Linux with uhid and a systemd user session (developed and
verified on Arch; shell examples are fish).

```fish
cargo install --path lfd-stationd --path lfd-stationctl   # or place the two binaries yourself
lfd-stationctl install                               # user-side files + prints the root steps

# root steps (fish; lfd-stationctl install prints them with concrete paths)
sudo cp ~/.local/share/lfd-stationd/72-lfd-stationd.rules /etc/udev/rules.d/; and sudo udevadm control --reload; and sudo udevadm trigger --subsystem-match=input --subsystem-match=hidraw --subsystem-match=misc
sudo modprobe uhid; and echo uhid | sudo tee /etc/modules-load.d/uhid.conf
```

`lfd-stationctl install` lays out the user-side files (the systemd user service
`lfd-stationd.service`, the environment.d SDL hide config, and a copy of the udev
rule); only the two steps above need root (udev rule + uhid module
loading). After that, plugging in USB just works (the service does not
wait for the pad).

- **The service name `lfd-stationd` and rule name `72-lfd-stationd.rules` are fixed
  and referenced by the installer — do not rename them.**
  `systemctl --user enable lfd-stationd` depends on the unit name, and the rule
  number 72 < 73 is deliberate (the `uaccess` tag is consumed by systemd's
  own `73-seat-late.rules`; a `99-` numbered rule is silently ineffective).
- **Idempotent upgrades**: upgrade = `cargo install --path …`, then run
  `lfd-stationctl install` **again** — user-side files are overwritten in place
  (no duplicates), udev rules and permissions are untouched; then
  `systemctl --user restart lfd-stationd` picks up the new binary.
- By default the physical pad is hidden from SDL games (only the virtual
  DualSense Edge is visible — no double input; environment.d only affects
  processes started afterwards, so **restart Steam**). To debug the
  physical pad itself, start `lfd-stationd --no-hide` once; restarting the
  service restores hiding.

### Web panel (optional)

With the daemon running, the panel is the browser console (like AriaNG
to Aria2):

```fish
cargo install --path lfd-station-web    # or place the binary yourself
lfd-station-web                          # foreground; open 127.0.0.1:19830
```

- Page: a status card (present / connection / battery (6 = charging) /
  firmware / relay rate / IMU stream, auto-refreshing every 2 s), LED
  control (presets on/breath/gradient/rainbow/off/default + colors +
  speed/brightness), a rumble test, an LCD wallpaper/animation card and
  a screen settings card. With the daemon down it shows "waiting for the
  daemon", with the pad unplugged "waiting for the device" — it recovers
  automatically, no error spam.
- LCD card: pick a PNG / still image (single-frame wallpaper) or a GIF
  (≤35-frame looping animation, frame rate from the GIF delays) and hit
  "upload to the screen"; the progress bar advances frame-by-frame and
  packet-by-packet (polling lcd_status), and while it runs the page makes
  it clear the **pad is temporarily offline and game input is paused**
  (~4.5 s per frame, a 35-frame GIF takes ~2.6 min). On failure it falls
  back to DInput automatically so you can retry; if it asks for a
  replug, unplug/replug once (no power-cycle needed). Screen settings
  card: sleep timer in minutes — the docs label this same command both
  "controller sleep" and "screen sleep"; it is treated as one setting,
  equivalent to `lfd-stationctl sleep` (docs/verified.md U6). The screen
  status-bar toggle is not implemented due to conflicting protocol
  semantics (U7, pending on-device arbitration).
- Commands go through the daemon's Unix socket (sharing its device
  ownership) — **no need to stop the service, the relay is never
  interrupted**; the page works offline (single embedded file, no
  external resources). Uploaded images land in the web backend's temp
  directory; conversion and upload happen inside the daemon, and the
  temp file is removed once the daemon answers.
- Safe default: no authentication, binds `127.0.0.1:19830` only;
  `--addr`/`--port` can change it, but a non-loopback address requires
  the explicit `--allow-non-loopback` flag or startup is refused.
- The one-line terminal version uses the same path:
  `lfd-stationctl status` (see the usage table).

## Usage

Service management:

```fish
systemctl --user status lfd-stationd        # status (active (running) = good)
systemctl --user restart lfd-stationd       # restart (after upgrade / hide changes)
journalctl --user -u lfd-stationd -f        # follow logs: one line per event
```

**Note: the CLI and the daemon are mutually exclusive.** `lfd-stationctl`
commands talk to the device directly, while the resident `lfd-stationd` owns it
(flock arbitration, see `docs/arbitration.md`). Stop the service
(`systemctl --user stop lfd-stationd`) before running `lfd-stationctl`, start it again
afterwards.

Subcommands (dangerous operations carry tiered confirmations in help and
at runtime; `lfd-stationctl --help` and each subcommand's `--help` have the full
usage):

| Command | What it does | Safety |
|---|---|---|
| `lfd-stationctl info` | Device info: model (84 = Apex 4) / MAC / firmware / battery (levels 0–5, 6 = charging — not a percentage) / CPU / connection (0 = dock, 1 = wired) / sensor | safe |
| `lfd-stationctl status` | One-line daemon status: present / connection / battery / firmware / relay rate / IMU (via the daemon socket — no direct device access, works while the daemon runs) | safe |
| `lfd-stationctl rumble <left> <right>` | Rumble test: both motors pulse once at the given 0–255 intensities | safe |
| `lfd-stationctl sleep [minutes]` | Query / set the auto-sleep timer (0–255 minutes; omit to query). The docs label this same command both "controller sleep" and "screen sleep" (the whole pad sleeps, screen included) — treated as one setting (see `docs/verified.md` U6) | safe |
| `lfd-stationctl mode [xinput\|dinput]` | USB mode switch (full semantics in `mode --help`): no args = show current mode from sysfs (DInput `04b4:2412` = full suite — gyro/back keys/profiles, only visible to machines running this suite; XInput `045e:028e` = generic Xbox 360 pad, plug-and-play anywhere but none of the suite features); `xinput` sends `05 ED` and the pad re-enumerates (brief disconnect is normal); `dinput [--wait s]` sends `A5 17` via usbfs (root/udev needed, like the LCD upload) and the daemon auto-takes-over on re-enumeration — `--wait s` polls for the return of `04b4:2412` | safe |
| `lfd-stationctl led <preset> [colors…] [--speed 0-100] [--brightness 0-100] [--slot 0-3]` | LED effects: on/breath/gradient/rainbow/off/default, effective immediately; surviving power-off requires the separate flash save | safe |
| `lfd-stationctl config dump [slot] [file]` | Export a profile backup: 790-byte config blob + 500-byte LED blob + metadata (`docs/dump-format.md`); slots 0–3 = pad profiles, 4–7 = NS mode, default 0. **Dump a factory baseline first on a new pad** | read-only |
| `lfd-stationctl config restore [--factory] <file> [--slot 0-7] [--yes]` | Restore: diffs current vs backup first, writes only with `--yes`; `--factory` = baseline re-write (k2 has no on-device factory-reset command; bring your own baseline) | confirmation |
| `lfd-stationctl config save [--slot 0-7] [--yes]` | Save to flash: survives power-off; without it changes are lost on power-off (`--yes` is the second confirmation) | double confirmation |
| `lfd-stationctl config title get [slot]` | Read a profile slot's title (blob 770..789, UTF-16LE, ≤10 code units; default slot 0) | read-only |
| `lfd-stationctl config title set <slot> <name> [--yes]` | Rename a profile slot: diffs first, writes only with `--yes`; touches just the 20 title bytes, lost on power-off until `config save`; titles over 10 code units (emoji count 2) are rejected up front | confirmation |
| `lfd-stationctl config use <slot>` | Switch the active profile (`05 50 05`): lights/mappings follow immediately; takes effect at once, no blob write, no save needed; unsaved edits on that slot fall back to its flash contents (conservative) | immediate |
| `lfd-stationctl config list` | List all 8 slot titles + the active marker (active-slot query goes first, re-applied after enumeration; reads config only, never LED) | read-only |
| `lfd-stationctl config import-fdg <.fdgprofile> [slot] [out]` | Import a community profile (raw config blob → restorable `.ap4dump`); pure file conversion, no device needed | file-only |
| `lfd-stationctl config export-fdg <.ap4dump> [out]` | Export to `.fdgprofile` (same format as the mac/Windows Space Station) | file-only |
| `lfd-stationd [--no-hide]` | The daemon (usually started by the service); `--no-hide` unhides the physical pad | — |

See the troubleshooting section below; the acceptance runbook is
`docs/acceptance.md`.

## Troubleshooting

- **No permission (EACCES / Permission denied reading hidraw or opening
  /dev/uhid)**: the udev rule is missing or not in effect. Run
  `lfd-stationctl install` and execute the printed root steps; verify with
  `getfacl /dev/uhid` (your user should have an ACL). The rule file must
  be `/etc/udev/rules.d/72-lfd-stationd.rules` (a number ≥ 73 lands after
  `73-seat-late.rules` and is silently ineffective — it looks like a
  permissions bug).
- **Service not running**: check `journalctl --user -u lfd-stationd -b` first.
  The service is `Restart=always`; rapid restart loops usually mean the
  binary moved (re-run `lfd-stationctl install` after upgrading to fix
  `ExecStart`) or the device ownership lock is held (next item).
- **`lfd-stationctl` says the device is held by lfd-stationd**: that is by design
  (flock arbitration between the CLI and the daemon; no concurrent command
  transactions). `systemctl --user stop lfd-stationd`, run the CLI, then start
  it again; see `docs/arbitration.md`.
- **Double input in Steam (two gamepads visible)**: the SDL hide only
  affects processes started afterwards — restart Steam. If you debugged
  with `--no-hide`, restarting the service restores hiding (the default
  start self-heals the hint).
- **Pad not discovered (nothing happens when plugged in)**: make sure the
  pad is in **DInput mode** (`lsusb` should show `04b4:2412`; XInput
  `045e:028e` is not used by this project — switch back with
  `lfd-stationctl mode dinput`).
  Discovery does not use names (all four interfaces share the VID:PID and
  product strings differ between wired/dock); it matches the report
  descriptor prefix `06 a0 ff` — follow
  `journalctl --user -u lfd-stationd -f`, one line per event. Missing
  permissions on the virtual pad's gyro/touchpad sub-devices are also
  covered by the rule (its third line authorizes the virtual DS
  sub-devices).

## License

MIT (attribution for ported reference code is in [NOTICE](NOTICE)).
