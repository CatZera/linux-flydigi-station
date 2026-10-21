# `.ap4dump` 配置档备份文件格式(版本 1)

> 工单 11(`lfd-stationctl config dump`)的导出产物;工单 12(restore)与
> 工单 13(`.fdgprofile` 互导)的地基。权威实现:`lfd-stationctl::config`
> (`encode_dump_file`);布局由 `lfd-stationctl/tests/config.rs` 的手写金样本
> 逐字节钉死。修改布局必须升格式版本,不得在版本 1 内偷改。

## 设计约束

- **无损**:config blob(790 B,v3.1 固件为 840 B)与 LED blob(500 B)
  以原始字节存放,不做任何重编码;restore(工单 12)原样写回即可。
- **字节稳定**:同一设备状态 + 同一 dump 时间戳 → 逐字节相同的文件
  (时间戳由调用方注入,见下)。
- **`.fdgprofile` 兼容的通路**:mac 项目实测 `.fdgprofile` 文件就是
  原始 790 字节 blob 本身(笔记 06 §3.2)。工单 13 互导 = 取出本格式
  中 offset 30 起的 config blob 字段,不需要二次解析。

## 布局(多字节整数一律小端)

```text
offset  size  field          说明
0       8     magic          "APX4DUMP"(41 50 58 34 44 55 4D 50)
8       2     format_ver     格式版本,当前 1
10      1     slot           导出的 cfgId:0–3 = 手柄配置档,4–7 = NS 模式 profile
11      1     device_type    DeviceType(84 = Apex 4),来自 05 EC 应答 byte 3
12      4     mac            05 EC 应答 bytes 5–8 原样(本协议只有 4 字节)
16      2     firmware       05 EC 应答 bytes 9–10 原样(nibble 展开规则见 protocol::DeviceInfo)
18      8     dumped_at      dump 时间,unix 秒(u64);由调用方注入
26      2     config_len     config blob 字节数(v3.0 = 790 = 0x0316)
28      2     led_len        LED blob 字节数(V2.0 = 500 = 0x01F4)
30      ..    config_blob    config blob 原始字节,config_len 长
..      ..    led_blob       LED blob 原始字节,led_len 长
```

版本 1 的 v3.0 导出总长 = 30 + 790 + 500 = **1320 字节**。

## 字段语义备注

- `dumped_at` 是唯一随时间变化的字段;"重复 dump 字节一致"指 blob
  内容一致;要整文件一致需固定该时间戳(接缝测试即如此注入)。
- `config_len` 以内为界:restore 写回时按 `config_len`/`led_len` 取数,
  不得按固定 790/500 假设(v3.1 固件是 840/84 包)。
- **工单 13 的 `import-fdg` 产物**:`.fdgprofile`(原始 config blob,
  v3.0 = 790 B、v3.1 = 840 B,按 blob 头 protoVersion 识别并与长度
  印证)包成本格式时,`.fdgprofile` 不携带的信息按下列口径补齐——
  LED 段为按笔记 06 §2 重构的出厂默认渐变;`mac`/`firmware` 记 0
  (非设备读取);`device_type` 记 84(本套件仅支持 Apex 4)。这些
  都是版本 1 布局内的合法取值,不改变格式契约。
- config blob 的 dataVersion 字段(blob 225..226)在设备**保存到
  flash** 时会被固件改写(笔记 06 §3.3):比较两次 dump 时应忽略这两
  字节;这是设备行为,不是本格式的要求。
- LED blob 为 V2.0 布局(笔记 06 §2);V3.0 可变长布局未在 Apex 4 上
  出现,版本 1 不承载,遇到时读路径按 50 包收满即校验失败报错。

## 读取端(工单 12/13)必须校验的项

1. magic 与 `format_ver == 1`;
2. `file_len == 30 + config_len + led_len`;
3. `config_len`/`led_len` 合理(config: 790 或 840;LED: 500)——
   长度异常按损坏文件拒绝,不猜。

工单 12 的权威读取实现:`lfd-stationctl::config::parse_dump_file`
(restore 与 `--factory` 基线回写共用)。restore 写回按头内长度
取数;若 config 长度与设备当前 blob 不一致(v3.0/v3.1 布局冲突),
restore 硬拒绝写入,`--yes` 不放行。

## `cmp` 忽略清单(2026-10-21 实机补充)

对同一状态先后导出的两份 dump 做整文件 `cmp` 时,**offset 18..26
(dumped_at,unix 秒 u64)必然不同**——这是元数据而非配置内容。
字节级一致性以 offset 30 起的 config blob(790/840B)与其后 LED blob
(500B)为准(验收 4 / verified.md C6、C7 即按此口径)。
