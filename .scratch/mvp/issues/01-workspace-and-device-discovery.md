# 01: Workspace 骨架与 Apex 4 设备发现

**What to build:** Rust workspace 落地(`lfd-stationd` 守护进程、`lfd-stationctl` CLI、共享协议 crate),守护进程能从零开始枚举 hidraw、以**报表描述符前缀 `06 a0 ff`** 认出 Flydigi Apex 4 的 DInput vendor 接口(不靠 VID:PID——四接口同 ID;不靠产品字符串——有线/底座字符串不同),并打开它。插着手柄跑 `lfd-stationd` 能清楚报告找到了哪个 hidraw 节点(有线与 2.4G 底座两种连接都认);手柄不在时安静等待、不报错崩溃;插拔过程中重复运行结果一致(发现逻辑幂等)。这是后面一切工单的地基,同时确立三条测试接缝的空壳(协议编解码 / 中继管线 / CLI 假传输层)。

**Blocked by:** None (can start immediately)

**Status:** resolved

- [ ] `cargo build` 通过;workspace 含 `lfd-stationd`、`lfd-stationctl` 与共享协议 crate 三个成员
- [ ] 有线 DInput(`04b4:2412`)插入时,守护进程以描述符前缀 `06 a0 ff` 定位 vendor 接口并成功打开读写
- [ ] 2.4G 底座连接同样被认出(与有线同 VID:PID、不同产品字符串,均不作为匹配依据)
- [ ] 手柄不在时进程正常空转等待,不崩溃、不刷错误
- [ ] 重复插拔后多次运行,发现结果一致且无残留状态(幂等)
- [ ] 设备发现逻辑有针对"假 hidraw 集合"的自动化测试(遍历/匹配/缺失三种情形)

## Comments

- 2026-10-21:已实现并合入 integration/mvp @ 9a22e7f — workspace 三 crate + 描述符前缀发现,幂等/静默;实机项(有线/底座真机定位)留 verified.md
- 评审修复(@ 4238bda)后全仓 231 测试全绿、clippy -D warnings 清零
