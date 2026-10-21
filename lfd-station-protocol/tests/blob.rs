//! 协议编解码接缝——config/LED blob 分包读应答(parcel)的金样本测试。
//!
//! 事实来源:笔记 06(LED 500B / config 790B blob 传输与实现契约)与
//! mac 项目 `Replies.swift` DInputReply.blobParcel(真机验证的判据):
//! parcel 应答混在 0x04 输入流里,`r[15]` 回显 = 读命令,序号在 `r[3]`,
//! 10 字节数据在 `r[5..14]`。样例帧按该布局构造,偏移不得改动。

use lfd_station_protocol::blob::{
    CMD_READ_CONFIG_BLOB, CMD_READ_LED_BLOB, CONFIG_PARCELS_V30, CONFIG_PARCELS_V31, LED_BLOB_LEN,
    LED_BLOB_PARCELS, ParcelAssembler, config_parcel_count, parse_blob_parcel,
};

/// 用序号字面量构造 parcel(每个 parcel 的数据填成可区分的字面值)。
fn parcel(index: u8, fill: u8) -> lfd_station_protocol::blob::BlobParcel {
    lfd_station_protocol::blob::BlobParcel {
        index,
        data: [fill; 10],
    }
}

/// 乱序到达的 parcel 按序号升序拼装(材料注明 parcel 可能乱序,
/// mac BlobAssembler 同样按序号重排)。期望值是手写的独立字面量,
/// 不是按实现方式重算的。
#[test]
fn assembler_orders_out_of_order_parcels_by_index() {
    let mut asm = ParcelAssembler::new();
    // 到达顺序 3,0,4,1,2;数据按序号填 0x30,0x00,0x40,0x10,0x20
    asm.add(parcel(3, 0x30)).unwrap();
    asm.add(parcel(0, 0x00)).unwrap();
    asm.add(parcel(4, 0x40)).unwrap();
    asm.add(parcel(1, 0x10)).unwrap();
    asm.add(parcel(2, 0x20)).unwrap();

    assert!(asm.is_complete(5), "5 个连续序号必须判定完整");
    let blob = asm.assemble(5).unwrap();
    let mut expected = Vec::new();
    for fill in [0x00u8, 0x10, 0x20, 0x30, 0x40] {
        expected.extend_from_slice(&[fill; 10]);
    }
    assert_eq!(blob, expected);
}

/// 覆盖检查只看"连续跨度 = 包数":0-based(0..N-1)与 1-based(1..N)
/// 两种口径都接受——材料间口径冲突(写 ack 实测 1-based,mac 读路径
/// 按原样 0-based),读侧不做假设,两种都算完整。
#[test]
fn completeness_accepts_both_index_bases() {
    let mut base1 = ParcelAssembler::new();
    for index in 1..=5u8 {
        base1.add(parcel(index, index)).unwrap();
    }
    assert!(base1.is_complete(5));
    assert_eq!(base1.assemble(5).unwrap().len(), 50);

    let mut base0 = ParcelAssembler::new();
    for index in 0..5u8 {
        base0.add(parcel(index, index)).unwrap();
    }
    assert!(base0.is_complete(5));
}

/// 缺包(4 个不同序号、跨度 5)不算完整,assemble 返回 None。
#[test]
fn missing_parcel_keeps_the_blob_incomplete() {
    let mut asm = ParcelAssembler::new();
    for index in [0u8, 1, 3, 4] {
        asm.add(parcel(index, index)).unwrap();
    }
    assert_eq!(asm.len(), 4);
    assert!(!asm.is_complete(5), "缺 2 号包:序号不连续");
    assert!(asm.assemble(5).is_none());
}

/// 尾随 parcel(读完 blob 后设备再吐最后序号一次,笔记 07 §8 陷阱 1)
/// 会造成同序号重复:数据一致 = 无害去重;数据不一致 = 冲突报错,
/// 绝不静默任选其一。
#[test]
fn duplicate_index_is_deduped_when_identical_and_rejected_when_conflicting() {
    let mut asm = ParcelAssembler::new();
    for index in 0..5u8 {
        asm.add(parcel(index, index)).unwrap();
    }
    // 同序号同数据:容忍
    asm.add(parcel(4, 4)).unwrap();
    assert!(asm.is_complete(5));

    // 同序号不同数据:冲突
    let conflict = asm.add(parcel(4, 0xEE)).unwrap_err();
    assert_eq!(conflict.index, 4);
}

/// 构造一条 parcel 应答帧(模拟设备行为):`04 ff f0 <idx> 00 <10B> <echo>`。
/// byte 15 回显、序号 r[3]、数据 r[5..14] 三个偏移是协议事实。
fn parcel_reply_frame(echo: u8, index: u8, data: &[u8; 10]) -> [u8; 32] {
    let mut frame = [0u8; 32];
    frame[0] = 0x04;
    frame[1] = 0xff;
    frame[2] = 0xf0;
    frame[3] = index;
    frame[5..15].copy_from_slice(data);
    frame[15] = echo;
    frame
}

/// config 读应答:回显 235(05 EB),序号与 10 字节数据按表解码。
#[test]
fn config_parcel_reply_decodes_index_and_payload() {
    let data = [0x00, 0x03, 0x4d, 0xff, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06];
    let frame = parcel_reply_frame(235, 0, &data);

    let parcel = parse_blob_parcel(&frame, 235).expect("235 parcel 应答必须解析成功");
    assert_eq!(parcel.index, 0);
    assert_eq!(parcel.data, data);
}

/// LED 读应答:回显 229(05 E5),同一布局。
#[test]
fn led_parcel_reply_decodes_with_its_own_echo() {
    let data = [0x00, 0x02, 0x03, 0x00, 0x02, 0x32, 0x32, 0x04, 0x03, 0xff];
    let frame = parcel_reply_frame(229, 7, &data);

    let parcel = parse_blob_parcel(&frame, 229).expect("229 parcel 应答必须解析成功");
    assert_eq!(parcel.index, 7);
    assert_eq!(parcel.data, data);
}

/// 回显不是所等命令的帧不是这条流的 parcel(调用方据此跳过/报错);
/// 短帧一概拒绝。
#[test]
fn foreign_echo_and_short_frames_are_not_parcels() {
    let data = [0u8; 10];
    let config_frame = parcel_reply_frame(235, 0, &data);

    // 235 的帧不 answering 229,反之亦然
    assert_eq!(parse_blob_parcel(&config_frame, 229), None);
    let led_frame = parcel_reply_frame(229, 0, &data);
    assert_eq!(parse_blob_parcel(&led_frame, 235), None);
    // 短帧(< 32)不满足输入帧形态
    assert_eq!(parse_blob_parcel(&config_frame[..31], 235), None);
    assert_eq!(parse_blob_parcel(&[], 235), None);
}

/// 照抄守卫:读命令与包数常量逐字一致(mac protocol.md §3 命令总表、
/// 笔记 06 §1:config 790 B = 79 parcel、LED 500 B = 50 parcel)。
#[test]
fn read_commands_and_parcel_constants_match_reference_verbatim() {
    assert_eq!(CMD_READ_CONFIG_BLOB, 235, "05 EB");
    assert_eq!(CMD_READ_LED_BLOB, 229, "05 E5");
    assert_eq!(CONFIG_PARCELS_V30, 79);
    assert_eq!(CONFIG_PARCELS_V31, 84);
    assert_eq!(LED_BLOB_PARCELS, 50);
    assert_eq!(LED_BLOB_LEN, 500);
    assert_eq!(CONFIG_PARCELS_V30 * 10, 790);
    assert_eq!(CONFIG_PARCELS_V31 * 10, 840);
}

/// config 包数从首 parcel 头推导,不写死:protoVersion(LE, blob[0..2])
/// `00 03` = v3.0 → 79;`01 03` = v3.1 → 840 B/84 parcel(SS4 SDK 口径,
/// 本固件未见,但读路径按头处理——笔记 06 §1、笔记 08 #12)。
#[test]
fn config_parcel_count_comes_from_the_first_parcel_header() {
    // 出厂 profile 实测头:protoVersion 00 03、packageCount 0x4D(77,
    // 固件笔误,实际传 79 parcel)——v3.0 必须特判,不能信 packageCount。
    let v30_header = [0x00, 0x03, 0x4d, 0xff, 0, 0, 0, 0, 0, 0];
    assert_eq!(config_parcel_count(&v30_header), 79);

    let v31_header = [0x01, 0x03, 0x54, 0xff, 0, 0, 0, 0, 0, 0];
    assert_eq!(config_parcel_count(&v31_header), 84);

    // 未知版本:退回 packageCount 字节(SS4 `ReadMappingConfigCommandXInput`
    // 的 else 分支口径)。
    let unknown_version = [0x00, 0x02, 0x50, 0, 0, 0, 0, 0, 0, 0];
    assert_eq!(config_parcel_count(&unknown_version), 0x50);
}

/// 包数推导的两级口径:0 号 parcel 到达前,只有 1 号且数据长得像 v3 头
/// 时给临时值(79/84);0 号一到,以它的完整规则(含未知版本退回
/// packageCount)为权威。中间 parcel 永远推不出包数。
#[test]
fn expected_parcels_upgrade_from_provisional_to_authoritative() {
    let mut asm = ParcelAssembler::new();
    // 只有中间号:不可知
    asm.add(parcel(5, 0x50)).unwrap();
    assert_eq!(asm.expected_config_parcels(), None);

    // 1 号先到、数据是 v3.0 头形态:临时 79
    let mut header = parcel(1, 0);
    header.data = [0x00, 0x03, 0x4d, 0xff, 0, 0, 0, 0, 0, 0];
    asm.add(header).unwrap();
    assert_eq!(asm.expected_config_parcels(), Some(79));

    // 1 号数据不是 v3 头形态(0-based 流的中间包):仍不可知
    let mut mid = parcel(1, 0);
    mid.data = [0xff, 0xff, 0x0a, 0, 0, 0, 0, 0, 0, 0];
    let mut other = ParcelAssembler::new();
    other.add(parcel(3, 0)).unwrap();
    other.add(mid).unwrap();
    assert_eq!(other.expected_config_parcels(), None);

    // 0 号到达:权威(这里是未知版本 → packageCount 0x0a)
    let mut zero = parcel(0, 0);
    zero.data = [0x00, 0x02, 0x0a, 0, 0, 0, 0, 0, 0, 0];
    other.add(zero).unwrap();
    assert_eq!(other.expected_config_parcels(), Some(0x0a));
}

// ---------------------------------------------------------------------------
// config 写路径帧编码(工单 12):start `05 EA <N> A0 <cfgId>`(234)+
// data `05 22 <10 B> A0 <idx>`(34)。事实来源:笔记 06 §4——注意参数序
// 与 LED 写(`05 E7 <cfgId> <N>`)不同:config 的 start 是 N 在前、
// A0 标记随后、cfgId 在第 5 字节。
// ---------------------------------------------------------------------------

use lfd_station_protocol::blob::{
    CONFIG_DATA_VERSION_OFFSET, encode_config_parcel, encode_config_write_start,
};
use lfd_station_protocol::command::{CMD_WRITE_CONFIG_DATA, CMD_WRITE_CONFIG_START};

/// v3.0(790B = 79 parcel)整写 start 帧,槽 0:期望字节手写自笔记 06 §4
/// 的帧形态 `05 EA <N> A0 <cfgId>`,14 字节零填充。
#[test]
fn config_write_start_encodes_parcel_count_then_a0_then_slot() {
    assert_eq!(
        encode_config_write_start(CONFIG_PARCELS_V30 as u8, 0),
        [0x05, 0xea, 0x4f, 0xa0, 0x00, 0, 0, 0, 0, 0, 0, 0, 0, 0]
    );
    // 槽 3:cfgId 跟在 A0 标记之后
    assert_eq!(
        encode_config_write_start(CONFIG_PARCELS_V30 as u8, 3),
        [0x05, 0xea, 0x4f, 0xa0, 0x03, 0, 0, 0, 0, 0, 0, 0, 0, 0]
    );
    // v3.1(840B = 84 parcel)同样成立,包数来自 blob 长度而非写死
    assert_eq!(
        encode_config_write_start(CONFIG_PARCELS_V31 as u8, 1)[2],
        84
    );
    // 命令字节的单一事实来源常量
    assert_eq!(CMD_WRITE_CONFIG_START, 234);
    assert_eq!(CMD_WRITE_CONFIG_DATA, 34);
}

/// config data 帧:`05 22 <10 B> A0 <idx>`,数据在 frame[2..12]、
/// A0 标记 frame[12]、发送侧 0-based 序号 frame[13](与 LED 的
/// `05 33` data 帧同构,仅命令字节不同)。
#[test]
fn config_parcel_frame_carries_ten_bytes_then_a0_then_zero_based_index() {
    let data = [0x00, 0x03, 0x4d, 1, 2, 3, 4, 5, 6, 7];
    assert_eq!(
        encode_config_parcel(0, &data),
        [
            0x05, 0x22, 0x00, 0x03, 0x4d, 1, 2, 3, 4, 5, 6, 7, 0xa0, 0x00
        ]
    );
    let last = encode_config_parcel(78, &data);
    assert_eq!(&last[..2], &[0x05, 0x22]);
    assert_eq!(last[12], 0xa0);
    assert_eq!(last[13], 78, "发送侧序号 0-based(ack 侧才是 1-based)");
}

/// dataVersion 在 config blob 内的偏移(225..226):保存到 flash 时固件
/// 会改写这两字节(笔记 06 §3.3),diff 必须忽略之——常量钉死偏移。
#[test]
fn data_version_offset_is_pinned_to_the_documented_blob_layout() {
    assert_eq!(CONFIG_DATA_VERSION_OFFSET, 225);
}
