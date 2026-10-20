//! CLI 接缝(spec Testing Decisions #3)——`config dump` 的 blob 读路径,
//! 对着假传输层按 79×10B 分包脚本化回放,含陷阱样本(乱序、1-based、
//! 尾随 parcel、缺包)。应答帧布局 = 笔记 06:回显 r[15]、序号 r[3]、
//! 10 B 数据 r[5..14];blob 布局 = 笔记 06 §3(config 790 B)。

use apex4_protocol::command::encode_command_frame;
use apex4ctl::config::read_config_blob;
use apex4ctl::transport::FakeTransport;

/// 按笔记 06 §3 的偏移表构造一份布局忠实的 790B config blob 金样本
/// (v3.0 头 + 随机 id + 出厂标题),期望值独立于实现。
fn golden_config_blob() -> Vec<u8> {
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

/// 把 blob 切成 parcel 应答帧流。`base` = 序号口径(0 或 1)。
fn parcel_frames(blob: &[u8], echo: u8, base: u8) -> Vec<Vec<u8>> {
    blob.chunks(10)
        .enumerate()
        .map(|(i, chunk)| {
            let mut frame = vec![0u8; 32];
            frame[0] = 0x04;
            frame[1] = 0xff;
            frame[2] = 0xf0;
            frame[3] = base + i as u8;
            frame[5..5 + chunk.len()].copy_from_slice(chunk);
            frame[15] = echo;
            frame
        })
        .collect()
}

/// 快乐路径:一条 `05 EB <slot>` 命令,79 个 parcel 按序回放,
/// 拼装结果与金样本逐字节一致;命令帧只发出一次。
#[test]
fn config_blob_is_read_as_79_parcels_and_reassembled_exactly() {
    let blob = golden_config_blob();
    let mut fake = FakeTransport::new();
    for frame in parcel_frames(&blob, 235, 0) {
        fake.push_reply(frame);
    }

    let read = read_config_blob(&mut fake, 0).expect("79 包回放必须拼装成功");

    assert_eq!(read, blob, "拼装结果必须与金样本逐字节一致");
    assert_eq!(read.len(), 790);
    // 命令只发一条:05 EB 00 + 零填充
    assert_eq!(
        fake.sent(),
        vec![encode_command_frame(235, &[0]).to_vec()],
        "parcel 流是一条命令换一串应答,不得逐包发命令"
    );
}
