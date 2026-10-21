//! CLI 接缝(spec Testing Decisions #3)——`.fdgprofile` ↔ `.ap4dump` 双向
//! 转换(工单 13)。金样本按笔记 06 §3(config blob)/§2(LED blob)的
//! 偏移表手工构造,期望值独立于实现;`.ap4dump` 头部期望按
//! docs/dump-format.md 逐字段手写。
//!
//! 事实:mac 项目实测 `.fdgprofile` 就是原始 790B config blob 本身
//! (无包装;笔记 06 §3.2),v3.1 固件为 840B(笔记 08 #12)。

use lfd_stationctl::fdgprofile::{ProfileLayout, export_fdg_from_dump, import_fdg_profile};

/// 按笔记 06 §3 的偏移表构造一份布局忠实的 790B `.fdgprofile` 金样本
/// (v3.0 头 + packageCount 77 笔误值 + 随机 id + 出厂标题)。
fn golden_fdgprofile_v30() -> Vec<u8> {
    let mut blob = vec![0xffu8; 790];
    blob[0] = 0x00;
    blob[1] = 0x03; // protoVersion v3.0,LE → 00 03
    blob[2] = 0x4d; // packageCount 77(固件笔误,实传 79 parcel)
    blob[225] = 0xab;
    blob[226] = 0xcd; // dataVersion = 随机 id
    let title: Vec<u16> = "常规游戏配置".encode_utf16().collect();
    for (i, unit) in title.iter().enumerate() {
        blob[770 + i * 2] = (*unit & 0xff) as u8;
        blob[771 + i * 2] = (*unit >> 8) as u8;
    }
    blob
}

/// 按笔记 06 §2 手写"出厂默认"LED blob 期望(500 B):gradient(mode 3)、
/// speed/brightness 50、4 组、每组前三单元蓝/红/绿(通道 0–100%)。
/// 未文档化的字节为零(参考实现对 k2 的编码口径,led 模块同此)。
fn expected_factory_led() -> Vec<u8> {
    let mut led = vec![0u8; 500];
    led[0] = 0x00;
    led[1] = 0x02; // version 00 02
    led[4] = 0x02; // loopEnd = 颜色数-1(gradient 3 色)
    led[5] = 50;
    led[6] = 50; // speed / brightness
    led[7] = 0x04; // rgb_num
    led[8] = 0x03; // mode 3 = gradient
    led[9..20].fill(0xff); // reserved 11 × FF
    for group in 0..4usize {
        let base = 20 + group * 30;
        let units: [(u8, u8, u8); 3] = [(0, 0, 100), (100, 0, 0), (0, 100, 0)];
        for (u, (r, g, b)) in units.iter().enumerate() {
            led[base + u * 3] = *r;
            led[base + u * 3 + 1] = *g;
            led[base + u * 3 + 2] = *b;
        }
    }
    led
}

/// 导入:790B v3.0 `.fdgprofile` 包成可 restore 的 v1 `.ap4dump`——
/// config 段逐字节等于源文件(无包装、无重编码),头部按
/// docs/dump-format.md 逐字段对照,LED 段为按文档重构的出厂默认。
#[test]
fn import_wraps_a_790b_v30_fdgprofile_into_a_restorable_dump() {
    let fdg = golden_fdgprofile_v30();
    let imported = import_fdg_profile(&fdg, 2, 1_769_000_000).expect("790B v3.0 导入必须成功");

    let bytes = &imported.file_bytes;
    // 头 30 字节:字段全部手写期望(docs/dump-format.md 布局表)
    assert_eq!(&bytes[..8], b"APX4DUMP", "magic");
    assert_eq!(&bytes[8..10], &[0x01, 0x00], "格式版本 1,LE");
    assert_eq!(bytes[10], 2, "槽位 = 参数");
    assert_eq!(bytes[11], 84, "DeviceType 84 = Apex 4(本套件唯一支持型号)");
    assert_eq!(&bytes[12..16], &[0; 4], "mac 未知 → 0");
    assert_eq!(&bytes[16..18], &[0; 2], "固件未知 → 0");
    assert_eq!(
        &bytes[18..26],
        &1_769_000_000u64.to_le_bytes(),
        "导入时间 = 调用方注入"
    );
    assert_eq!(&bytes[26..28], &790u16.to_le_bytes(), "config_len 790");
    assert_eq!(&bytes[28..30], &500u16.to_le_bytes(), "led_len 500");
    // config 段 = .fdgprofile 原始字节本身
    assert_eq!(&bytes[30..820], &fdg[..]);
    // LED 段 = 出厂默认(.fdgprofile 不含灯效数据)
    assert_eq!(&bytes[820..], &expected_factory_led()[..]);
    assert_eq!(bytes.len(), 30 + 790 + 500);

    assert_eq!(imported.config_len, 790);
    assert_eq!(imported.layout, ProfileLayout::V30);
}

/// v3.1 布局(840B,本固件未见但 SDK 存在——笔记 08 #12):按头内
/// protoVersion(`01 03`)识别并接受,config 段原样 840 字节进 dump
/// (按头内长度处理,不截断、不补零)。
#[test]
fn import_accepts_an_840b_v31_fdgprofile_by_header() {
    let mut fdg = vec![0xffu8; 840];
    fdg[0] = 0x01;
    fdg[1] = 0x03; // protoVersion v3.1,LE → 01 03
    fdg[2] = 0x54; // packageCount 84
    fdg[839] = 0x5a; // v3.1 尾部(motion curve 段)标记字节,验证不丢尾巴

    let imported = import_fdg_profile(&fdg, 0, 1).expect("840B v3.1 按头导入必须成功");

    let bytes = &imported.file_bytes;
    assert_eq!(&bytes[26..28], &840u16.to_le_bytes(), "config_len 840");
    assert_eq!(&bytes[28..30], &500u16.to_le_bytes(), "led_len 500");
    assert_eq!(&bytes[30..870], &fdg[..], "config 段原样 840 字节");
    assert_eq!(bytes.len(), 30 + 840 + 500);
    assert_eq!(imported.config_len, 840);
    assert_eq!(imported.layout, ProfileLayout::V31);
}

// ---- 拒绝路径:长度不在已知集合、或与头部版本矛盾,都是损坏文件 ----

/// 长度不是 790/840(如截断的 700B):InvalidData,错误要说明观察到
/// 的长度与两个已知配对,让用户能判断文件怎么了。
#[test]
fn import_rejects_an_unknown_length() {
    let err = import_fdg_profile(&vec![0xffu8; 700], 0, 1).expect_err("700B 必须被拒绝");
    assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
    let msg = err.to_string();
    assert!(msg.contains("700"), "错误要指出观察到的长度:{msg}");
    assert!(
        msg.contains("790") && msg.contains("840"),
        "错误要给出已知配对:{msg}"
    );
}

/// 头长矛盾:790B 文件配 v3.1 头(01 03)——版本说 840、文件是 790,
/// 自相矛盾,宁可拒绝也不猜按哪个为准。
#[test]
fn import_rejects_a_version_length_mismatch() {
    let mut fdg = vec![0xffu8; 790];
    fdg[0] = 0x01;
    fdg[1] = 0x03; // v3.1 头配 790B:矛盾
    let err = import_fdg_profile(&fdg, 0, 1).expect_err("头长矛盾必须被拒绝");
    assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
    let msg = err.to_string();
    assert!(
        msg.contains("790") && msg.contains("[01, 03]"),
        "错误要指出两个观察事实:{msg}"
    );
}

/// 连 2 字节版本头都不够的文件:直接拒绝,不越界读。
#[test]
fn import_rejects_a_file_shorter_than_the_version_header() {
    let err = import_fdg_profile(&[0x00], 0, 1).expect_err("过短文件必须被拒绝");
    assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
}

// ---- 导出:.ap4dump → .fdgprofile(offset 30 起的 config 段原样取出) ----

/// 手写一份完整 v1 `.ap4dump`(30B 头按 docs/dump-format.md 逐字段构造,
/// 槽位 5、config 790B + LED 500B),与实现完全独立。
fn hand_written_dump_v30() -> Vec<u8> {
    let mut dump = Vec::with_capacity(30 + 790 + 500);
    dump.extend_from_slice(b"APX4DUMP");
    dump.extend_from_slice(&1u16.to_le_bytes()); // 格式版本 1
    dump.push(5); // 槽位 5(NS 模式 profile 之一)
    dump.push(84); // DeviceType 84 = Apex 4
    dump.extend_from_slice(&[0x07, 0xce, 0x96, 0x54]); // MAC 原始 4 字节
    dump.extend_from_slice(&[0x35, 0x68]); // 固件原始两字节
    dump.extend_from_slice(&1_769_000_000u64.to_le_bytes());
    dump.extend_from_slice(&790u16.to_le_bytes());
    dump.extend_from_slice(&500u16.to_le_bytes());
    dump.extend_from_slice(&golden_fdgprofile_v30());
    dump.extend_from_slice(&expected_factory_led());
    dump
}

/// 导出:从合法 dump 取出 offset 30 起、按头内 config_len 长度的
/// config 段,即得 `.fdgprofile`(原始 blob 本身,无包装无重编码);
/// 槽位号一并读出供 CLI 摘要使用。
#[test]
fn export_extracts_the_config_section_as_the_fdgprofile() {
    let dump = hand_written_dump_v30();
    let exported = export_fdg_from_dump(&dump).expect("合法 dump 导出必须成功");

    assert_eq!(exported.fdg_bytes, golden_fdgprofile_v30());
    assert_eq!(exported.fdg_bytes.len(), 790);
    assert_eq!(exported.config_len, 790);
    assert_eq!(exported.slot, 5);
}

/// 导出侧的 dump 结构校验(docs/dump-format.md 读取端必校验项 1–3):
/// magic 不是 APX4DUMP、格式版本不是 1、config/LED 长度不在已知值
/// (790/840、500)的,都是损坏或未知文件,拒绝而不是猜。
#[test]
fn export_rejects_structurally_invalid_dumps() {
    let cases: [(&str, Vec<u8>); 4] = [
        ("坏 magic", {
            let mut d = hand_written_dump_v30();
            d[0] = b'X';
            d
        }),
        ("未知格式版本", {
            let mut d = hand_written_dump_v30();
            d[8] = 0x02;
            d
        }),
        ("LED 长度异常", {
            let mut d = hand_written_dump_v30();
            d.truncate(30 + 790 + 499);
            d[28..30].copy_from_slice(&499u16.to_le_bytes());
            d
        }),
        ("config 长度异常", {
            let mut d = hand_written_dump_v30();
            d.truncate(30 + 791 + 500);
            d[26..28].copy_from_slice(&791u16.to_le_bytes());
            d
        }),
    ];
    for (name, dump) in cases {
        let err = export_fdg_from_dump(&dump).expect_err(&format!("{name}的 dump 必须被拒绝"));
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidData, "{name}:{err}");
    }
}

// ---- 往返一致(工单验收:转换往返不丢字节) ----

/// `.fdgprofile → import → export → .fdgprofile` 逐字节一致:config 段
/// 在两个方向上都原样搬运,往返不得引入任何变化。
#[test]
fn fdgprofile_round_trips_through_a_dump_byte_for_byte() {
    let fdg = golden_fdgprofile_v30();
    let imported = import_fdg_profile(&fdg, 3, 42).expect("导入必须成功");
    let exported = export_fdg_from_dump(&imported.file_bytes).expect("导出必须成功");

    assert_eq!(exported.fdg_bytes, fdg, "往返必须逐字节一致");
    assert_eq!(exported.slot, 3, "导入时的槽位要能往返读回");
}

/// `dump → export → import → dump 的 config 段` 逐字节一致:从真实
/// dump(带设备元数据的 v1 文件)导出的 .fdgprofile 再导入回来,
/// config 数据不丢、不重排。
#[test]
fn dump_config_section_survives_the_export_import_round_trip() {
    let dump = hand_written_dump_v30();
    let exported = export_fdg_from_dump(&dump).expect("导出必须成功");
    let reimported = import_fdg_profile(&exported.fdg_bytes, 5, 7).expect("再导入必须成功");

    assert_eq!(
        &reimported.file_bytes[30..30 + 790],
        &dump[30..30 + 790],
        "config 段往返必须逐字节一致"
    );
}
