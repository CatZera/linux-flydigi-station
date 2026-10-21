//! CLI 接缝(spec Testing Decisions #3)——`lfd-stationctl rumble` 对着假传输层跑:
//! 断言写出的命令字节(启动帧 + 停震帧,各 12 字节零填充)与输出。
//! 震动命令是 fire-and-forget(0x0F 不在回显集合),全程不等待应答。

use std::time::Duration;

use lfd_stationctl::rumble::run_rumble;
use lfd_stationctl::transport::FakeTransport;

/// 参考实现实发的震动命令形态(legacy.py L155–L157:`[5, 0x0F, L, R]`,
/// 这里按 12 字节零填充帧发出),随后跟一条停震帧(强度 00 00)。
#[test]
fn rumble_pulses_both_motors_then_stops() {
    let mut fake = FakeTransport::new();

    let output = run_rumble(&mut fake, 0x80, 0xff, Duration::ZERO)
        .expect("fire-and-forget 路径在没有应答时也必须成功");

    assert_eq!(
        fake.sent(),
        [
            vec![0x05, 0x0f, 0x80, 0xff, 0, 0, 0, 0, 0, 0, 0, 0],
            vec![0x05, 0x0f, 0x00, 0x00, 0, 0, 0, 0, 0, 0, 0, 0],
        ],
        "必须先发启动帧再发停震帧,顺序不可换"
    );
    assert!(
        output.contains("128") && output.contains("255"),
        "输出要点名两侧马达的实际强度:\n{output}"
    );
}

/// 强度 0 也按同样流程走(等价于只发停震):链路测试本身就是用户意图,
/// 不替用户猜"0 没意义"。
#[test]
fn rumble_with_zero_intensity_still_sends_both_frames() {
    let mut fake = FakeTransport::new();
    run_rumble(&mut fake, 0, 0, Duration::ZERO).unwrap();
    assert_eq!(fake.sent().len(), 2);
}
