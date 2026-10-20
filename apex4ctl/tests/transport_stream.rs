//! 传输层接缝的流式扩展——blob 读需要"一条命令、多条应答":
//! `wait_reply`(不发新命令,等下一条回显对齐的帧)与
//! `drain_pending`(排空输入队列,尾随 parcel 防护)。
//!
//! FakeTransport 的语义必须与 HidrawTransport 一致:等待时跳过回显
//! 不符的帧,排空后队列即空,否则接缝测试会与真机行为分叉。

use std::io;

use apex4ctl::transport::{CommandTransport, FakeTransport};

fn parcel_reply_frame(echo: u8, index: u8) -> Vec<u8> {
    let mut frame = vec![0u8; 32];
    frame[0] = 0x04;
    frame[1] = 0xff;
    frame[2] = 0xf0;
    frame[3] = index;
    frame[5] = index; // 数据首字节 = 序号,便于区分
    frame[15] = echo;
    frame
}

/// 普通输入状态帧(byte 15 = 0x1a,不在回显集合)。
fn plain_input_frame() -> Vec<u8> {
    let mut frame = vec![0u8; 32];
    frame[0] = 0x04;
    frame[1] = 0xfe;
    frame[15] = 0x1a;
    frame
}

/// wait_reply 不发命令(不记录 sent)、跳过回显不符的帧、按序取出
/// 下一条回显对齐的应答;应答耗尽 = 设备静默(TimedOut)。
#[test]
fn wait_reply_skips_foreign_frames_and_sends_nothing() {
    let mut fake = FakeTransport::new();
    fake.push_reply(plain_input_frame());
    fake.push_reply(parcel_reply_frame(235, 0));
    fake.push_reply(parcel_reply_frame(229, 0)); // 别的命令的应答
    fake.push_reply(parcel_reply_frame(235, 1));

    let reply = fake.wait_reply(235).expect("必须跳过普通帧后取到 235 应答");
    assert_eq!(reply[3], 0);

    let next = fake
        .wait_reply(235)
        .expect("必须跳过 229 帧后取到下一条 235");
    assert_eq!(next[3], 1);

    let err = fake.wait_reply(235).expect_err("应答耗尽必须报设备静默");
    assert_eq!(err.kind(), io::ErrorKind::TimedOut);

    assert!(fake.sent().is_empty(), "wait_reply 不发命令,sent 必须为空");
}

/// drain_pending 丢弃队列中所有未消费帧:下一次等待从零开始
/// (真机上这是"尾随 parcel 不污染下一次读"的排空动作)。
#[test]
fn drain_pending_discards_everything_queued() {
    let mut fake = FakeTransport::new();
    fake.push_reply(parcel_reply_frame(235, 78)); // 上一次读的尾随 parcel
    fake.push_reply(parcel_reply_frame(235, 78));

    fake.drain_pending();

    let err = fake.wait_reply(235).expect_err("排空后必须没有残留");
    assert_eq!(err.kind(), io::ErrorKind::TimedOut);
}
