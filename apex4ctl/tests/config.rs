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

/// parcel 可能乱序到达(mac BlobAssembler 按序号重排的先例):确定的
/// 乱序回放(奇数序号先、偶数后、首包夹在中间)必须拼出同一份 blob。
#[test]
fn out_of_order_parcels_are_reassembled_by_index() {
    let blob = golden_config_blob();
    let mut frames = parcel_frames(&blob, 235, 0);
    // 确定性乱序:1,3,5..77, 0,2,4..78
    let mut shuffled: Vec<Vec<u8>> = Vec::new();
    for frame in frames.iter().skip(1).step_by(2) {
        shuffled.push(frame.clone());
    }
    for frame in frames.iter().step_by(2) {
        shuffled.push(frame.clone());
    }

    let mut fake = FakeTransport::new();
    for frame in shuffled {
        fake.push_reply(frame);
    }

    assert_eq!(read_config_blob(&mut fake, 0).unwrap(), blob);
}

/// 序号口径冲突防护:1-based 回放(序号 1..=79)必须拼出与 0-based
/// 同一份 blob——组装只看连续覆盖,两种口径都可服务。
#[test]
fn one_based_index_stream_reads_the_same_blob() {
    let blob = golden_config_blob();
    let mut fake = FakeTransport::new();
    for frame in parcel_frames(&blob, 235, 1) {
        fake.push_reply(frame);
    }

    assert_eq!(read_config_blob(&mut fake, 0).unwrap(), blob);
}

/// 陷阱 1(尾随 parcel):config 读完成后设备再吐两条最后序号的旧
/// parcel;随后的 LED 读必须不受污染(收尾排空把残留丢弃)。
#[test]
fn trailing_parcels_do_not_leak_into_the_next_blob_read() {
    use apex4ctl::config::read_led_blob;

    let config = golden_config_blob();
    let led: Vec<u8> = (0..500).map(|i| (i % 251) as u8).collect();

    let mut fake = FakeTransport::new();
    for frame in parcel_frames(&config, 235, 0) {
        fake.push_reply(frame);
    }
    // 读完 79 包后,设备又吐了两条 78 号旧 parcel(尾随)
    let mut trailing = parcel_frames(&config, 235, 0);
    fake.push_reply(trailing.pop().unwrap());
    fake.push_reply(trailing.pop().unwrap());

    assert_eq!(read_config_blob(&mut fake, 0).unwrap(), config);

    // LED 读:此时才把 LED 应答入队(设备的应答跟着命令走)
    for frame in parcel_frames(&led, 229, 0) {
        fake.push_reply(frame);
    }
    assert_eq!(read_led_blob(&mut fake, 0).unwrap(), led);
}

/// 缺包:只有 78 个 parcel,组装不可能完整——等待耗尽(设备静默)
/// 的超时错误必须上抛,绝不交付残缺 blob。
#[test]
fn missing_parcel_is_an_error_not_a_truncated_blob() {
    let blob = golden_config_blob();
    let mut fake = FakeTransport::new();
    let mut frames = parcel_frames(&blob, 235, 0);
    frames.remove(40); // 丢一个中间包
    for frame in frames {
        fake.push_reply(frame);
    }

    let err = read_config_blob(&mut fake, 0).expect_err("缺包必须报错");
    assert_eq!(err.kind(), std::io::ErrorKind::TimedOut);
}

/// 同序号不同数据的 parcel = 数据流自相矛盾:宁可 InvalidData 也不
/// 任选其一(串槽污染正是这种静默选择造成的)。
#[test]
fn conflicting_parcel_data_is_rejected() {
    let blob = golden_config_blob();
    let mut fake = FakeTransport::new();
    let mut frames = parcel_frames(&blob, 235, 0);
    let real_first = frames.remove(0);
    let mut forged = real_first.clone();
    forged[5] ^= 0xff;
    fake.push_reply(real_first);
    for frame in frames.drain(..38) {
        fake.push_reply(frame);
    }
    fake.push_reply(forged); // 篡改包夹在流中间,必须在完成前被读到
    for frame in frames {
        fake.push_reply(frame);
    }

    let err = read_config_blob(&mut fake, 0).expect_err("冲突 parcel 必须报错");
    assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
    assert!(err.to_string().contains("0"), "错误要指出冲突序号:{err}");
}
