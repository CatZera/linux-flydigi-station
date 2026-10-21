# 设备属主仲裁:CLI 与守护进程不争抢 hidraw

状态:机制已定并实现(工单 02);两侧接线已完成——CLI 随工单 02,
守护进程随工单 07(启动即持锁,进程存续期间不放)。

## 为什么需要仲裁

hidraw 字符设备**不强制独占打开**:两个进程可以同时对 `/dev/hidrawN`
持有读写句柄,内核不会拒绝第二个。对 Apex 4 的 vendor 命令通道来说,
这有两个后果:

1. 命令应答混在 `0x04` 输入流里、以 byte 15 回显标识;多帧 blob 传输
   (config 790B / LED 500B 的分块写)更要求命令帧与其 ack 严格成对。
   两条并发的命令流会把对方的应答当成自己的,分块序列直接错乱。
2. 内核把每条输入 report 投递到**每一个**打开的文件,所以数据不会被
   "抢走",但这不改变上一条:并发事务本身就是错的。

因此约定:**同一时刻只允许一个进程作为属主对设备做命令事务。**

## 机制

对约定锁文件做 `flock(LOCK_EX | LOCK_NB)` 独占加锁:

- 锁文件:`$XDG_RUNTIME_DIR/lfd-stationd.device.lock`
  (systemd 用户会话保证的 per-user tmpfs;无 `XDG_RUNTIME_DIR` 时退到
  `/tmp/lfd-stationd-device-<uid>.lock`);
- 申请失败**立刻**返回 `WouldBlock`,绝不阻塞等待;
- 锁挂在打开的文件描述上:持有进程退出(包括崩溃、被 kill)时内核
  自动释放,**不存在陈旧锁文件**问题,无需 PID 清理逻辑;
- 这是**建议锁**:不配合本约定的第三方进程(如 hidrd、抓包工具)
  不受影响,它们本来也不发命令。

实现:`lfd-stationd::arbitration::DeviceClaim`
(`try_claim()` / `try_claim_at(path)`,持有即锁,`Drop` 即释放)。

## 参与方与接线

| 进程 | 行为 |
|---|---|
| `lfd-stationctl`(CLI) | 每次运行先 `try_claim()`:失败则提示"设备由 lfd-stationd 持有"并退出(不等待、不重试);成功则凭据随 [`HidrawTransport`] 存续持有,命令做完随进程退出释放。已接线(本工单)。 |
| `lfd-stationd`(守护进程) | 启动即 `try_claim()`:失败则人话退出(另一 lfd-stationd/lfd-stationctl 持有);成功则凭据随进程存续持有——守护进程常驻、随时可能开中继会话,空窗期放锁会让 CLI 的命令事务与下一次接入竞态。已接线(工单 07)。 |

CLI 一侧的体验约定:`lfd-stationctl` 检测到 `WouldBlock` 时,错误信息点名
"另一进程持有(如 lfd-stationd 守护进程)",并指回本文件。

## 已知边界

- `flock` 在同一进程内对**不同**的打开文件描述同样互斥(锁属于
  open file description,不属于进程),所以同进程双句柄不会绕过仲裁。
- NFS 等网络文件系统上 `flock` 语义不保证;锁文件在 tmpfs/本地 /tmp,
  不涉及。
- 仲裁覆盖的是"命令事务",不阻止只读的旁观工具读输入流——那正是
  hidraw 广播语义,无害。
