# 01: 守护进程 Unix socket 状态/命令接口

**What to build:** lfd-stationd 内建 `$XDG_RUNTIME_DIR/lfd-station.sock`:GET status(JSON:在位/连接/电量/固件/报文率/IMU 推流/版本)、POST led/rumble/info-refresh。命令走 daemon 持有的设备句柄(与输入流分时复用,短暂互斥);info 低速缓存 + 插拔刷新;中继循环加每秒报文计数。

**Blocked by:** None (can start immediately)

**Status:** resolved

- [ ] socket 起停随守护进程生命周期;路径退化 /tmp/lfd-station-<uid>.sock
- [ ] status 两态金样本(有设备/无设备);v1 版本字段
- [ ] led/rumble 命令帧字节经假设备会话断言;命令期间中继输入丢弃有测试
- [ ] info 缓存 60s/插拔刷新;报文率计数
- [ ] 三关全绿

## Comments

- 2026-10-22:两段实现合入 6e7d72b(375 测试);协议 v1 见 socket 报告——status/info/led/rumble,一行 JSON;字段只增不删。
