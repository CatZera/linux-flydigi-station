//! 协议编解码接缝——config/LED blob 分包读应答(parcel)的金样本测试。
//!
//! 事实来源:笔记 06(LED 500B / config 790B blob 传输与实现契约)与
//! mac 项目 `Replies.swift` DInputReply.blobParcel(真机验证的判据):
//! parcel 应答混在 0x04 输入流里,`r[15]` 回显 = 读命令,序号在 `r[3]`,
//! 10 字节数据在 `r[5..14]`。样例帧按该布局构造,偏移不得改动。

use apex4_protocol::blob::parse_blob_parcel;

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
