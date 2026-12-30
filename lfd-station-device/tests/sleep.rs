//! sleep 执行核接缝(M4-4 工单 04,自 lfd-stationctl 移入后 CLI 与
//! 守护进程 socket 命令共用):查询走 payload 回显事务(读 `05 F2 03`),
//! 设置只写不等应答(写 `05 F2 02 <t>`)。应答样本转抄 mac protocol.md
//! §3/§11 实测(payload `f2 03 0f ff`,值 15 在 byte 5)。
//!
//! 裁决背景(M4-4 工单 04):文档把同一对字节同时标为"手柄睡眠"
//! (Space Station General›Controller›Sleep UI,set verified)与"屏幕
//! 睡眠"(SS4/MP 的 XInput `A5 30 04/05` 行映射到同一对 DInput 字节)
//! ——DInput 只有一对字节,按同一设置处理,不另设第二条命令
//! (docs/verified.md U6)。

use std::io;

use lfd_station_device::sleep::{run_sleep_get, run_sleep_set};
use lfd_station_device::transport::FakeTransport;

/// `05 F2 03` 实测应答形态:payload 回显 `f2 03` 在偏移 3,值 15 在
/// byte 5,byte 15 = 0(不走 byte-15 回显)。
const REPLY_F2_GET: [u8; 32] = [
    0x04, 0xff, 0xf0, 0xf2, 0x03, 0x0f, 0xff, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0,
];

/// 普通输入状态帧(byte 15 = 0x1a):查询时应被跳过,不当应答用。
const PLAIN_INPUT_FRAME: [u8; 32] = [
    0x04, 0xfe, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x1a,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
];

#[test]
fn sleep_get_sends_f2_03_and_renders_the_value() {
    let mut fake = FakeTransport::new();
    // 输入流先来普通状态帧:必须跳过,等到 payload 回显匹配的应答为止
    fake.push_reply(PLAIN_INPUT_FRAME.to_vec());
    fake.push_reply(REPLY_F2_GET.to_vec());

    let output = run_sleep_get(&mut fake).expect("金样本应答必须渲染成功");

    assert_eq!(
        fake.sent(),
        [vec![0x05, 0xf2, 0x03, 0, 0, 0, 0, 0, 0, 0, 0, 0]],
        "查询命令必须是 05 F2 03 零填充 12 字节"
    );
    assert!(
        output.contains("15") && output.contains("分钟"),
        "输出必须给出睡眠时间数值与单位:\n{output}"
    );
}

#[test]
fn sleep_set_sends_f2_02_value_without_waiting_for_a_reply() {
    let mut fake = FakeTransport::new();
    // 注意:不注入任何应答——写路径不等回显,必须照样成功
    let output = run_sleep_set(&mut fake, 30).unwrap();

    assert_eq!(
        fake.sent(),
        [vec![0x05, 0xf2, 0x02, 30, 0, 0, 0, 0, 0, 0, 0, 0]],
        "设置命令必须是 05 F2 02 <t> 零填充 12 字节"
    );
    assert!(output.contains("30"), "输出要复述设置的值:\n{output}");
}

#[test]
fn sleep_get_times_out_when_the_device_stays_silent() {
    // F2 族是否应答实机未确认:静默时按超时报错,不猜测
    let mut fake = FakeTransport::new();
    let err = run_sleep_get(&mut fake).unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::TimedOut);
}
