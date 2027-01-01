<div align="center">
  <a href="#features">
    <img src="docs/assets/hero-banner.svg" alt="Linux Flydigi Station — Pure-Rust Open-Source Driver &amp; Offline Web Console for Flydigi Apex 4" width="100%" />
  </a>

  <br /><br />

  <p>
    <a href="docs/verified.md"><img src="https://img.shields.io/badge/Hardware-Apex%204%20(fw%206.8.3.6)%20Verified-22c58b?style=flat-square&amp;labelColor=0f172a" alt="Hardware Verified: Flydigi Apex 4 fw 6.8.3.6" height="22" /></a>
    <img src="https://img.shields.io/badge/Rust-6--Crate%20Workspace-fb923c?style=flat-square&amp;labelColor=0f172a&amp;logo=rust&amp;logoColor=ffffff" alt="Pure Rust 6-Crate Workspace" height="22" />
    <img src="https://img.shields.io/badge/Linux-uhid%20%2F%20hidraw-38bdf8?style=flat-square&amp;labelColor=0f172a&amp;logo=linux&amp;logoColor=ffffff" alt="Linux uhid &amp; hidraw" height="22" />
    <a href="./LICENSE"><img src="https://img.shields.io/github/license/CatZera/linux-flydigi-station?style=flat-square&amp;color=22c58b&amp;labelColor=0f172a" alt="MIT License" height="22" /></a>
    <a href="https://github.com/CatZera/linux-flydigi-station/issues"><img src="https://img.shields.io/github/issues/CatZera/linux-flydigi-station?style=flat-square&amp;color=a78bfa&amp;labelColor=0f172a" alt="GitHub Issues" height="22" /></a>
  </p>

  <p>
    <sub>
      <a href="#features"><strong>✨&nbsp;核心特性</strong></a> &nbsp;·&nbsp;
      <a href="#screenshots"><strong>📸&nbsp;控制台预览</strong></a> &nbsp;·&nbsp;
      <a href="#compat"><strong>📊&nbsp;系统与硬件要求</strong></a> &nbsp;·&nbsp;
      <a href="#install"><strong>📦&nbsp;一键安装</strong></a> &nbsp;·&nbsp;
      <a href="#cli"><strong>🛠️&nbsp;CLI 与排障</strong></a> &nbsp;·&nbsp;
      <a href="#community"><strong>🤝&nbsp;反馈与文档</strong></a>
    </sub>
  </p>
</div>

> [!IMPORTANT]
> **非官方开源项目 · Unofficial Community Suite for Linux**
>
> 本项目是 **Flydigi Apex 4（飞智八爪鱼 4）** 在 Linux 下的独立开源驱动与空间站替代（MIT），已在真实硬件（有线 USB · DInput `04b4:2412` · 固件 `6.8.3.6` · Arch Linux）完成全栈实机验证。详细逐项实机记录见 [docs/verified.md](docs/verified.md)。
>
> An open-source (MIT) Linux driver & offline Space Station replacement for the **Flydigi Apex 4** — hardware-verified on real wired Apex 4 (`fw 6.8.3.6`, Arch Linux). Bug reports & firmware/dock tests are welcome at [GitHub Issues](https://github.com/CatZera/linux-flydigi-station/issues).

---

<p align="center">
  <img src="docs/assets/feature-cards.svg" alt="500 Hz Virtual DualSense Edge · < 1 ms Offline Web Console · 6 Modes ForceAdapt · 160x80 LCD" width="100%" />
</p>

**Linux Flydigi Station** 用纯 Rust 构建了一个零 Electron、零外链的 Linux 飞智八爪鱼 4 套件：后台守护进程 `lfd-stationd` 以 **500 Hz** 将陀螺仪、背键与震动无感中继为原生虚拟 DualSense Edge；离线 Web 控制台 `lfd-station-web` 与 `lfd-stationctl` 通过 Unix socket 共享设备通道，**无需停服**即可完成全套硬件调参。

<a id="features"></a>

## ✨ 核心特性 · Highlights

<table>
  <tr>
    <td width="50%" valign="top">
      <h3>🎮 500 Hz 虚拟 DualSense Edge 中继</h3>
      <p>通过内核 <code>/dev/uhid</code> 与 <code>hid-playstation</code> 暴露原生 PS5 手柄（Steam 直接识别陀螺仪、触摸板与双马达震动）；默认对 SDL 游戏隐藏物理设备避免双输入，常驻内存 ~1.1 MB，插入 USB 即自动工作。</p>
    </td>
    <td width="50%" valign="top">
      <h3>🖥️ 10 屏离线 Web 空间站（双风格）</h3>
      <p>单二进制内嵌，零外部 CDN，默认仅监听 <code>127.0.0.1</code>。支持<strong>旗舰暗钛</strong>与<strong>Linux 极客 TUI</strong> 一键热切，全宽平铺工作台 + 2× HiDPI 矢量曲线，首页附带 6 档快捷灯效一键直发实机。</p>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <h3>⚡ 6 模式力反馈扳机 &amp; 60 Hz 双摇杆</h3>
      <p>完整支持常规 / 赛车 / 后坐力 / 狙击 / 扳机锁 / 握把同步震动 6 种自适应扳机模式与实时阻力剖面曲线；左右摇杆同屏 60 Hz 实时圆度雷达、可拖拽 P1/P2 贝塞尔曲线与 34 秒 ADC 校准向导。</p>
    </td>
    <td width="50%" valign="top">
      <h3>🧩 8 槽板载配置 · 背键 · 宏编辑器</h3>
      <p>支持 0–3 手柄档与 4–7 NS 档切换/重命名/两步 Flash 固化；交互手柄图点选 M1–M4 背键与全键重映射（单击/连发/宏/键鼠）；10ms 精度动作时间线（5 宏 × 64 步），并与 Windows/mac 社区 <code>.fdgprofile</code> 互导。</p>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <h3>🖼️ 免 Root 小屏壁纸与 GIF 动图</h3>
      <p>支持 160×80 PNG 单帧（~6.7s）与 ≤35 帧循环 GIF 动图（3 帧 ~15.5s）直传手柄小屏，内置 5 套零版权程序化预设；借助 udev <code>uaccess</code> 权限免 Root 完成 <code>XInput ↔ DInput</code> 切模与自动重连恢复。</p>
    </td>
    <td width="50%" valign="top">
      <h3>🛡️ 免停服亚毫秒并发 &amp; 全栈 CLI</h3>
      <p>Web 与 <code>lfd-stationctl status</code> 经守护进程 Unix socket 无锁快通道通信（本地 RTT &lt; 1 ms），调参不打断游戏输入；直连 CLI 命令通过 <code>flock</code> 安全仲裁属主，配套 32B Wire Hex 实时报文诊断与脱敏 Issue 报告生成。</p>
    </td>
  </tr>
</table>

---

<a id="screenshots"></a>

## 📸 控制台预览 · Screenshots

<table>
  <tr>
    <td width="50%" align="center">
      <img src="docs/assets/preview-gamer.jpg" alt="旗舰暗钛风格 — 总览、快捷灯效与 8 槽管理" width="100%" />
      <sub><strong>旗舰暗钛</strong> · 总览、快捷灯效与 8 槽配置档</sub>
    </td>
    <td width="50%" align="center">
      <img src="docs/assets/preview-geek.jpg" alt="Linux 极客 TUI — IPC 拓扑、实时协议代码流与内置终端" width="100%" />
      <sub><strong>Linux 极客 TUI</strong> · IPC 拓扑、协议代码流与内置终端</sub>
    </td>
  </tr>
</table>

<details>
<summary><strong>🖼️ 查看更多页面截图（RGB / 手柄互动双栏 · 60 Hz 双摇杆圆度与曲线）</strong></summary>

<br />

<table>
  <tr>
    <td width="50%" align="center">
      <img src="docs/assets/preview-common.jpg" alt="RGB 灯效、震动、休眠与实时手柄光导预览" width="100%" />
      <sub><strong>RGB / 震动 / 休眠</strong> · 实时光导预览 + 2×2 平铺参数</sub>
    </td>
    <td width="50%" align="center">
      <img src="docs/assets/preview-joystick.jpg" alt="双摇杆 60 Hz 实时圆度雷达与 2× HiDPI 贝塞尔曲线" width="100%" />
      <sub><strong>双摇杆与圆度</strong> · 60 Hz 同屏雷达 + 2× HiDPI 可拖拽曲线</sub>
    </td>
  </tr>
</table>

</details>

---

<a id="compat"></a>

## 📊 支持系统、环境要求与实机状态 · Requirements &amp; Compatibility

### 🖥️ 系统与运行环境要求

| 维度 | 要求与支持范围 | 说明 |
| :--- | :--- | :--- |
| **发行版（Distros）** | **Arch Linux / CachyOS / EndeavourOS** *(主力实机验证)*<br>**Fedora / Nobara · Ubuntu 24.04+ / Debian 12+ / Pop!_OS · openSUSE · SteamOS 3 / Bazzite** | 零外部 C 库依赖（仅需标准 glibc）；**非 systemd 发行版**（如 Gentoo OpenRC / Alpine）需手动将 `lfd-stationd` 设为后台服务并配置设备权限 |
| **Linux 内核** | **≥ 6.4**（推荐 `6.6 LTS+`） | 需启用内核模块 `uhid`、`hid-playstation`（6.4+ 原生识别虚拟 DualSense Edge `054c:0df2`）、`hidraw` 与 `usbfs` |
| **CPU 架构** | **`x86_64`**（预编译 Release / 源码） · **`aarch64`**（源码自动编译） | 预编译包无外部桌面库依赖；源码编译仅需 Rust **≥ 1.88**（Edition 2024），无需 C/GTK/WebKit 开发包 |
| **会话与权限** | `systemd` 用户会话 + `systemd-udevd` + 一次性 `sudo` 落位规则 | `72-lfd-stationd.rules` 通过 `uaccess` 授予当前登录用户访问权；日常运行与 LCD 上传均**免 Root** |
| **Web 控制台** | 任意现代浏览器（Chrome / Firefox / Zen / Edge 等） | 可选组件，单二进制 100% 离线运行，默认仅监听 `127.0.0.1:19830` |

### 🎮 手柄模式与实机验证状态

| 连接模式 / 能力 | USB ID | 状态 | 说明 |
| :--- | :--- | :--- | :--- |
| **有线 USB · DInput（推荐）** | `04b4:2412` | **✅ 全栈实机通过** | 500 Hz 虚拟 DualSense Edge、6 轴 IMU、8 槽配置、ForceAdapt、宏、摇杆、RGB/震动（fw `6.8.3.6`） |
| **有线 USB · XInput 切模与 LCD** | `045e:028e` | **✅ 实机通过** | `mode xinput ↔ dinput` 双向切换、普通用户免 Root 小屏 PNG/GIF 上传与自动回切 |
| **2.4G 无线底座** | `04b4:2412` | **🧪 待实机验证** | 协议通道已预留，欢迎有底座的玩家提交实机报告 |
| **蓝牙直连** | — | **❌ 不支持** | 硬件蓝牙无 vendor 接口且仅变化发包，协议层死路 |

完整逐项验收台账见 [docs/verified.md](docs/verified.md)，手动验收步骤见 [docs/acceptance.md](docs/acceptance.md)。

---

<a id="install"></a>

## 📦 一键安装与启动 · Installation

### 一键安装脚本（推荐 · `curl` 通用）

自动安装 `lfd-stationd`、`lfd-stationctl`、`lfd-station-web`、图标及用户侧 `systemd` / SDL 隐身配置到 `~/.local`（有 GitHub Release 时自动校验 `SHA256SUMS` 秒装预编译二进制，尚无 Release 或在 `aarch64` 下自动回退源码编译）：

```bash
# 方式 A：全自动安装（含 sudo 落位 72-lfd-stationd.rules + 加载 uhid + 启用后台服务）
curl -fsSL https://raw.githubusercontent.com/CatZera/linux-flydigi-station/main/install.sh | bash -s -- --setup-system

# 方式 B：仅安装用户侧文件（不自动调用 sudo，结束后打印 2 条 root 命令供自行审阅执行）
curl -fsSL https://raw.githubusercontent.com/CatZera/linux-flydigi-station/main/install.sh | bash
```

> 常用选项（加在 `bash -s --` 之后）：
> - 安装到系统目录 `/usr/local`：`... | bash -s -- --system --setup-system`
> - 强制从源码编译：`... | bash -s -- --from-source`
> - 指定 Release 版本：`... | bash -s -- --version v0.1.0`
> - 卸载：`curl -fsSL https://raw.githubusercontent.com/CatZera/linux-flydigi-station/main/install.sh | bash -s -- --uninstall`
>
> 如需先审阅脚本再执行：`curl -fsSL https://raw.githubusercontent.com/CatZera/linux-flydigi-station/main/install.sh -o install.sh && less install.sh && bash install.sh --setup-system`。

> [!NOTE]
> - **服务名 `lfd-stationd` 与规则名 `72-lfd-stationd.rules` 固定互指，请勿改名**（`uaccess` 由 systemd 的 `73-seat-late.rules` 消费，编号 `≥ 73` 会静默失效）。
> - **首次安装或改完隐身后请重启 Steam**，使 `environment.d` 物理设备隐身生效（无双输入）。
> - **升级**：重跑一次上面的 `curl` 安装命令即可幂等覆盖并重启服务。

### 启动与管理

```bash
# 查看常驻守护进程状态与实时日志（开机自启，插上手柄即自动 500 Hz 中继）
systemctl --user status lfd-stationd
journalctl --user -u lfd-stationd -f

# 按需启动离线 Web 空间站（默认仅监听 http://127.0.0.1:19830/）
lfd-station-web
```

> 如需监听非本机地址，需显式加 `--addr <IP> --allow-non-loopback`；调试物理手柄本体时可临时运行 `lfd-stationd --no-hide`。

<details>
<summary><strong>🛠️ 手动 <code>cargo</code> 源码编译与分步落位（含 <code>fish</code> 命令）</strong></summary>

<br />

```fish
# 编译安装三个二进制（需 Rust >= 1.88 / Edition 2024，零外部 C 库依赖）
git clone https://github.com/CatZera/linux-flydigi-station.git
cd linux-flydigi-station
cargo install --path lfd-stationd --path lfd-stationctl --path lfd-station-web

# 生成用户侧 systemd 服务、SDL 隐身配置与 udev 规则副本
lfd-stationctl install

# 执行仅有的两步 root 操作（fish 语法；bash 用户把 `; and` 换成 `&&`）
sudo cp ~/.local/share/72-lfd-stationd.rules /etc/udev/rules.d/; and sudo udevadm control --reload; and sudo udevadm trigger --subsystem-match=input --subsystem-match=hidraw --subsystem-match=misc --subsystem-match=usb
sudo modprobe uhid; and echo uhid | sudo tee /etc/modules-load.d/uhid.conf

# 启用并启动守护进程
systemctl --user enable --now lfd-stationd
```

</details>

---

<a id="cli"></a>

## 🛠️ CLI 命令参考与排障 · CLI &amp; Troubleshooting

> 日常状态查看可用 `lfd-stationctl status`（走守护进程 socket，无需停服务）；其余直连硬件的 CLI 子命令与守护进程互斥（见 [docs/arbitration.md](docs/arbitration.md)），运行前先 `systemctl --user stop lfd-stationd`，结束后再 `start`。

<details>
<summary><strong>📖 展开完整 <code>lfd-stationctl</code> 子命令速查表</strong></summary>

<br />

| 命令 | 作用 | 安全级 |
| :--- | :--- | :--- |
| `lfd-stationctl status` | 一行版守护进程状态：在位/连接/电量/固件/报文率/IMU（无需停服务） | 安全 |
| `lfd-stationctl info` | 设备信息：型号/MAC/固件/电量（0–5 级，6=充电）/连接类型（0=底座，1=有线） | 安全 |
| `lfd-stationctl mode [xinput\|dinput]` | 查询或双向切换 USB 模式（`dinput --wait 5` 可自动等待回连） | 安全 |
| `lfd-stationctl rumble <左> <右>` | 左右马达震动测试（0–255） | 安全 |
| `lfd-stationctl sleep [分钟]` | 查询/设置手柄与小屏统一休眠时间（0–255 分钟，0=从不） | 安全 |
| `lfd-stationctl led <预设> [颜色…] [--speed] [--brightness] [--slot]` | 灯效：`on / breath / gradient / rainbow / off / default`（即时生效，断电保留需 save） | 安全 |
| `lfd-stationctl config list` | 列出 8 槽标题与当前激活槽 | 纯读 |
| `lfd-stationctl config use <槽>` | 立即切换激活配置档（`0–7`） | 即时 |
| `lfd-stationctl config dump [槽] [文件]` | 导出 790B config + 500B LED 完整备份（建议新手柄先备份基线，格式见 [docs/dump-format.md](docs/dump-format.md)） | 纯读 |
| `lfd-stationctl config restore [--factory] <文件> [--slot] [--yes]` | 先 diff 再写入恢复（`--yes` 确认） | 需确认 |
| `lfd-stationctl config save [--slot] [--yes]` | 固化内存改动到板载 Flash（两步确认防误写） | 二次确认 |
| `lfd-stationctl config title get\|set <槽> [名] [--yes]` | 读取或修改槽位标题（UTF-16LE，≤10 码元） | 需确认 |
| `lfd-stationctl config import-fdg / export-fdg` | 与 Windows/mac 社区 `.fdgprofile` 格式纯文件互导 | 纯文件 |

</details>

<details>
<summary><strong>🔧 展开常见问题排障（权限 / 双输入 / 找不到手柄 / 设备占用）</strong></summary>

<br />

- **无权限（`EACCES` / `Permission denied`）**：确认已安装 `/etc/udev/rules.d/72-lfd-stationd.rules` 并重触发 udev，运行 `getfacl /dev/uhid` 应看到当前用户的 ACL（同时确保规则含 `045e:028e` 以免 Root 使用 LCD 上传与切模）。
- **Steam 里看到两个手柄（双输入）**：`environment.d` 仅对之后启动的进程生效，重启 Steam 即可。
- **插上手柄没反应**：确认手柄处于 **DInput 模式**（`lsusb` 见 `04b4:2412`）；若处于 XInput（`045e:028e`），可执行 `lfd-stationctl mode dinput` 或在 Web 面板顶部点「切回 DInput」。
- **CLI 提示「设备由 lfd-stationd 持有」**：这是 `flock` 属主仲裁的设计保护——Web 调参无需停服；跑直连 CLI 前先 `systemctl --user stop lfd-stationd`，用完再 `start`。
- **查看实时日志**：`journalctl --user -u lfd-stationd -f`，插拔、速率与错误均一句一条。

</details>

---

<a id="community"></a>

## 🤝 反馈、文档与致谢 · Community &amp; Docs

- **问题反馈与实机报告**：欢迎在 [**GitHub Issues**](https://github.com/CatZera/linux-flydigi-station/issues) 提交 Bug、功能建议或不同固件/2.4G 底座兼容性报告（Web 面板 `0` 号标签页支持一键生成脱敏 Markdown 诊断块）。
- **核心文档**：[实机验证记录](docs/verified.md) · [手动验收 Runbook](docs/acceptance.md) · [备份档格式](docs/dump-format.md) · [属主仲裁机制](docs/arbitration.md) · [架构决策 ADR](docs/adr/0001-peer-application-crates-and-shared-device-layer.md)。
- **开源致谢**：协议与架构参考来源的完整声明见 [NOTICE](NOTICE)。

<div align="center">
  <br />
  <sub>Released under the <a href="./LICENSE"><strong>MIT License</strong></a> · Open-Source Linux Driver &amp; Space Station for Flydigi Apex 4</sub>
</div>
