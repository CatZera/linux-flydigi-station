//! /dev/uhid 内核 ABI 的事件序列化金样本。
//!
//! uhid 事件 = u32 type + 打包 union(最大成员 uhid_create2_req,
//! 4096 字节数据区),整事件固定 4376 字节、每次 write 恰好一个完整事件。
//! 布局照抄参考实现 uhid.py 的 ctypes 结构体(照抄内核 uapi uhid.h)。

use lfd_stationd::uhid::{
    UHID_EVENT_SIZE, UhidEvent, create2_event, get_report_reply_event, input2_event, parse_event,
    set_report_reply_event,
};

fn u32le(buf: &[u8], off: usize) -> u32 {
    u32::from_le_bytes(buf[off..off + 4].try_into().unwrap())
}
fn u16le(buf: &[u8], off: usize) -> u16 {
    u16::from_le_bytes(buf[off..off + 2].try_into().unwrap())
}

#[test]
fn create2_event_lays_out_the_packed_uhid_create2_req() {
    let rd = vec![0x06, 0xA0, 0xFF, 0xC0];
    let event = create2_event("Apex 4 (DualSense Edge)", 0x054C, 0x0DF2, &rd);

    assert_eq!(event.len(), UHID_EVENT_SIZE);
    assert_eq!(u32le(&event, 0), 11, "UHID_CREATE2 = 11");
    // name@4 起最长 128,UTF-8 截断至 127 + NUL 填充
    assert_eq!(&event[4..27], b"Apex 4 (DualSense Edge)");
    assert_eq!(event[4 + 127], 0, "NUL 结尾");
    // phys@132、uniq@196 空串区
    assert!(event[132..260].iter().all(|&b| b == 0));
    // rd_size@260、bus@262、vendor@264、product@268、version@272、country@276
    assert_eq!(u16le(&event, 260), 4, "rd_size");
    assert_eq!(u16le(&event, 262), 0x03, "bus = BUS_USB");
    assert_eq!(u32le(&event, 264), 0x054C, "vendor = Sony");
    assert_eq!(u32le(&event, 268), 0x0DF2, "product = DualSense Edge");
    assert_eq!(u32le(&event, 272), 0, "version");
    assert_eq!(u32le(&event, 276), 0, "country");
    // rd_data@280 起原样拷贝
    assert_eq!(&event[280..284], &[0x06, 0xA0, 0xFF, 0xC0]);
}

#[test]
fn input2_and_reply_events_use_their_union_offsets() {
    let input = input2_event(&[0x01, 0x80, 0x40]);
    assert_eq!(input.len(), UHID_EVENT_SIZE);
    assert_eq!(u32le(&input, 0), 12, "UHID_INPUT2 = 12");
    assert_eq!(u16le(&input, 4), 3, "size@4");
    assert_eq!(&input[6..9], &[0x01, 0x80, 0x40], "data@6");

    let reply = get_report_reply_event(7, 0, &[0x09, 0x74]);
    assert_eq!(reply.len(), UHID_EVENT_SIZE);
    assert_eq!(u32le(&reply, 0), 10, "UHID_GET_REPORT_REPLY = 10");
    assert_eq!(u32le(&reply, 4), 7, "内核请求 id@4 原样回");
    assert_eq!(u16le(&reply, 8), 0, "err@8");
    assert_eq!(u16le(&reply, 10), 2, "size@10");
    assert_eq!(&reply[12..14], &[0x09, 0x74], "data@12");

    let set_reply = set_report_reply_event(9, 0xFFFF);
    assert_eq!(set_reply.len(), UHID_EVENT_SIZE);
    assert_eq!(u32le(&set_reply, 0), 14, "UHID_SET_REPORT_REPLY = 14");
    assert_eq!(u32le(&set_reply, 4), 9);
    assert_eq!(u16le(&set_reply, 8), 0xFFFF);
}

#[test]
fn parse_event_decodes_kernel_to_userspace_events() {
    // UHID_OUTPUT:data@4、size@4100、rtype@4102(参考实现字段序)
    let mut buf = vec![0u8; UHID_EVENT_SIZE];
    buf[0..4].copy_from_slice(&6u32.to_le_bytes());
    buf[4..7].copy_from_slice(&[0x02, 0x01, 0x40]);
    buf[4100..4102].copy_from_slice(&3u16.to_le_bytes());
    buf[4102] = 1;
    assert_eq!(
        parse_event(&buf),
        Some(UhidEvent::Output {
            rtype: 1,
            data: vec![0x02, 0x01, 0x40],
        })
    );

    // UHID_GET_REPORT:id@4、rnum@8、rtype@9
    let mut buf = vec![0u8; UHID_EVENT_SIZE];
    buf[0..4].copy_from_slice(&9u32.to_le_bytes());
    buf[4..8].copy_from_slice(&42u32.to_le_bytes());
    buf[8] = 0x09;
    buf[9] = 0;
    assert_eq!(
        parse_event(&buf),
        Some(UhidEvent::GetReport {
            id: 42,
            rnum: 0x09,
            rtype: 0,
        })
    );

    // UHID_SET_REPORT:id@4、rnum@8、rtype@9、size@10、data@12
    let mut buf = vec![0u8; UHID_EVENT_SIZE];
    buf[0..4].copy_from_slice(&13u32.to_le_bytes());
    buf[4..8].copy_from_slice(&43u32.to_le_bytes());
    buf[8] = 0x01;
    buf[9] = 2;
    buf[10..12].copy_from_slice(&2u16.to_le_bytes());
    buf[12..14].copy_from_slice(&[0xAA, 0xBB]);
    assert_eq!(
        parse_event(&buf),
        Some(UhidEvent::SetReport {
            id: 43,
            rnum: 0x01,
            rtype: 2,
            data: vec![0xAA, 0xBB],
        })
    );

    // START/STOP/OPEN/CLOSE:只携带 type
    let mut buf = vec![0u8; UHID_EVENT_SIZE];
    buf[0..4].copy_from_slice(&2u32.to_le_bytes());
    assert_eq!(parse_event(&buf), Some(UhidEvent::Start));

    // 短缓冲拒绝
    assert_eq!(parse_event(&[0u8; 8]), None);
}
