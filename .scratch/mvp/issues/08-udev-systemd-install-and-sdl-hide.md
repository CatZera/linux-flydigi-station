# 08: udev + systemd 用户服务安装与 SDL 隐身

**What to build:** 一次安装、永久生效的部署形态:udev 规则(编号 **< 73**,如 `72-lfd-stationd.rules`,`uaccess` tag 由 systemd `73-seat-late.rules` 消费;覆盖 hidraw 读写与 `/dev/uhid`)授权非 root 访问;systemd 用户服务让手柄插入后自动开始工作。默认通过 environment.d 写 SDL ignore hint 隐藏物理手柄(SDL2/SDL3 两种拼写都要),游戏只看到虚拟 DualSense;`--no-hide` 可关。对应 MVP 验收第 1 条的部署半边。示例/服务命令按 fish 写。

**Blocked by:** 03, 04, 05

**Status:** resolved

- [ ] 安装规则后非 root 用户可直接运行守护进程,读写 hidraw 与 /dev/uhid
- [ ] USB 有线插入 → 用户服务自动启动 → Steam 识别虚拟 DualSense Edge(验收 1 的部署链路)
- [ ] SDL2 与 SDL3 游戏默认只看到虚拟手柄,无双重输入
- [ ] `--no-hide` 关闭隐身后物理手柄对 SDL 可见(调试路径可用)
- [ ] udev 规则编号 < 73,重装/升级软件包不破坏授权

## Comments

- 2026-10-21:已实现并合入 integration/mvp @ 63f029d — lfd-stationctl install 两步安装,72-lfd-stationd.rules 三授权行,SDL 双拼写隐身/--no-hide;udevadm/systemd-analyze 已过,整链实机待验
- 评审修复(@ 4238bda)后全仓 231 测试全绿、clippy -D warnings 清零
