//! CLI 接缝(spec Testing Decisions #3)——`lfd-stationctl info` 对着假传输层跑:
//! 断言写出的命令字节(05 EC 零填充 12 字节)与解析后的输出格式。
//! 不依赖任何硬件;应答样本逐字节转抄 PROTOCOL.md 附录。

use std::io;

use lfd_stationctl::info::run_info;
use lfd_stationctl::transport::FakeTransport;

/// PROTOCOL.md 附录逐字转抄的真实 236 应答(底座连接)。
const REAL_REPLY_236: [u8; 32] = [
    0x04, 0xff, 0xf0, 0x54, 0x00, 0x07, 0xce, 0x96, 0x54, 0x35, 0x68, 0x04, 0x02, 0x00, 0x02, 0xec,
    0x00, 0x00, 0xe3, 0x00, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
];

/// 参考实现 `read_device_info` 实发的命令帧(legacy.py L142)。
const EXPECTED_COMMAND: [u8; 12] = [0x05, 0xec, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

#[test]
fn info_sends_the_padded_frame_and_formats_every_field() {
    let mut fake = FakeTransport::new();
    fake.push_reply(REAL_REPLY_236.to_vec());

    let output = run_info(&mut fake).expect("金样本应答必须渲染成功");

    // 写出的命令字节:05 EC + 10 个零,恰 12 字节
    let sent = fake.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0], EXPECTED_COMMAND);

    // 输出:七个字段全部在场,语义正确(底座连接、等级电量)
    for expected in [
        "Apex 4",
        "07:ce:96:54",
        "6.8.3.5",
        "4/5",
        "wch ch573",
        "2.4G 底座",
        "传感器类型",
    ] {
        assert!(
            output.contains(expected),
            "info 输出缺少 {expected:?}:\n{output}"
        );
    }
    // 电量必须按等级展示,不得出现百分比形态(如 80%)
    assert!(!output.contains('%'), "电量是等级不是百分比:\n{output}");
}

#[test]
fn charging_sentinel_and_wired_connection_are_rendered_with_their_semantics() {
    // 同一条应答改成:插线(byte 13 = 1)+ 充电中(byte 11 = 6)
    let mut wired_charging = REAL_REPLY_236;
    wired_charging[13] = 1;
    wired_charging[11] = 6;

    let mut fake = FakeTransport::new();
    fake.push_reply(wired_charging.to_vec());

    let output = run_info(&mut fake).unwrap();
    assert!(output.contains("充电中"), "6 必须展示为充电中:\n{output}");
    assert!(
        output.contains("有线"),
        "byte 13 = 1 必须展示为有线:\n{output}"
    );
}

#[test]
fn unparseable_reply_is_an_error_not_a_guess() {
    use lfd_stationctl::transport::CommandTransport;

    struct RawReplyTransport(Vec<u8>);
    impl CommandTransport for RawReplyTransport {
        fn transact(&mut self, _: &[u8]) -> io::Result<Vec<u8>> {
            Ok(self.0.clone())
        }
        fn drain_pending(&mut self) {}
        fn wait_reply(&mut self, _: u8) -> io::Result<Vec<u8>> {
            unreachable!()
        }
        fn send(&mut self, _: &[u8]) -> io::Result<()> {
            Ok(())
        }
        fn transact_payload_echo(&mut self, _: &[u8], _: &[u8]) -> io::Result<Vec<u8>> {
            unreachable!()
        }
    }

    // 回显不是 236 的普通输入帧(`04 FE …`,byte 15 不在回显集合):
    // 宁可报错也不展示猜出来的字段
    let mut plain = [0u8; 32];
    plain[0] = 0x04;
    plain[1] = 0xfe;
    plain[15] = 0x1a;

    let mut raw = RawReplyTransport(plain.to_vec());

    let err = run_info(&mut raw).unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::InvalidData);
}

#[test]
fn transport_failure_propagates() {
    // 假传输层没有更多应答(设备静默/超时):原样上抛 IO 错误
    let mut fake = FakeTransport::new();
    let err = run_info(&mut fake).unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::TimedOut);
}
