# lfd-stationd

Flydigi Apex 4(飞智八爪鱼4)Linux 统一支持套件:输入增强(陀螺仪/背键/双马达震动中继成虚拟 DualSense Edge)+ 配置管理(灯效、配置档备份恢复)。Rust workspace:守护进程 `lfd-stationd` + CLI `lfd-stationctl`。

- 需求定稿(MVP)spec:`.scratch/mvp/spec.md`
- 协议参考材料(已实测的报文/命令/校准常数,开发时逐条对照):`/home/pigsy/data/projects/active/flydigi/materials/`
- 每条命令实机验证后记入 `docs/verified.md`

## Agent skills

### Issue tracker

Issues 以本地 markdown 文件追踪,一个 feature 一个目录,位于 `.scratch/<feature>/`。见 `docs/agents/issue-tracker.md`。

### Triage labels

使用五个默认 triage 标签字符串(`needs-triage`/`needs-info`/`ready-for-agent`/`ready-for-human`/`wontfix`)。见 `docs/agents/triage-labels.md`。

### Domain docs

single-context:根目录 `GLOSSARY.md` + `docs/adr/`。见 `docs/agents/domain.md`。
