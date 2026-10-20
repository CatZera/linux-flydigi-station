# 10: `apex4ctl led` 灯效

**What to build:** 灯效设置命令:500B LED blob 分块写入(`05 E7` + `05 33`),跟踪 ack——索引 1-based,头包 ack=0xFF。用户设置灯效后**立即生效**,手柄断电重启后**保持**(配合工单 12 的 flash 保存语义说明何时需要保存)。预设若干常用灯效(常色/呼吸/彩虹等,以协议文档与实测能力为准),支持自定义颜色参数。

**Blocked by:** 02

**Status:** ready-for-agent

- [ ] `apex4ctl led <预设/参数>` 立即改变手柄灯效
- [ ] 分块写全部 500B 完成:ack 序列(1-based,头包 0xFF)核对通过,丢失/乱序有处理
- [ ] 手柄断电重启后灯效保持
- [ ] 分块协议与 ack 语义有基于记录样本的测试;实机验证记入 `docs/verified.md`
