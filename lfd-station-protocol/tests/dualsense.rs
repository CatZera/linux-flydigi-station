//! DualSense(Edge)侧协议常量与 feature report 应答表测试。
//!
//! 描述符与 blob 逐字节照抄参考实现 `_ds5/ds5_usb.py`(真机捕获,
//! 来源链 openflydigi ← inputtino,MIT);内核 hid-playstation 逐字节
//! 比较描述符、按精确长度检查 feature 应答,这里用金样本锁死。

use lfd_station_protocol::dualsense::{
    product_id_dualsense, product_id_dualsense_edge, report_descriptor, served_feature_report,
    sony_vendor_id,
};

/// 测试本地 hex 解码:金样本以参考实现原文的 hex 字符串为准。
fn unhex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).expect("合法 hex"))
        .collect()
}

#[test]
fn report_descriptor_is_verbatim_289_bytes_from_real_hardware() {
    let rd = report_descriptor();
    // 主机逐字节比较真 DualSense 描述符,289 字节(描述符声明 feature
    // 0x0B/0x0C;inputtino 的 273 字节副本缺这两个,已被弃用)。
    assert_eq!(rd.len(), 289);
    assert_eq!(
        unhex(
            "05010905a1018501093009310932093509330934150026ff007508950681020600ff09209501810205010939150025073500463b016514750495018142650005091901290f150025017501950f81020600ff0921950d81020600ff0922150026ff0075089534810285020923952f9102850509339528b10285080934952fb102850909249513b102850a0925951ab102850b09419529b102850c09429529b10285200926953fb102852109279504b10285220940953fb10285800928953fb10285810929953fb1028582092a9509b1028583092b953fb1028584092c953fb1028585092d9502b10285a0092e9501b10285e0092f953fb10285f00930953fb10285f10931953fb10285f20932950fb10285f40935953fb10285f509369503b102c0"
        ),
        rd
    );
}

#[test]
fn sony_ids_match_dualsense_edge_emulation_target() {
    assert_eq!(sony_vendor_id(), 0x054C);
    assert_eq!(product_id_dualsense(), 0x0CE6);
    // Edge = 同描述符 + 换 product id;hid-playstation 只凭 0x0DF2 置 is_edge
    assert_eq!(product_id_dualsense_edge(), 0x0DF2);
}

#[test]
fn served_feature_reports_carry_id_prefix_and_exact_kernel_lengths() {
    // 内核 probe 期读取 0x05(41)/0x09(20)/0x20(65),任一长度差一字
    // 即 "expected 20 got 19" detach;blob 存储不含 id、应答时恰好前缀一次。
    let r05 = served_feature_report(0x05).expect("0x05 必须可应答");
    assert_eq!(r05.len(), 41, "0x05 应答含 id 恰 41 字节");
    assert_eq!(r05[0], 0x05);

    let r09 = served_feature_report(0x09).expect("0x09 必须可应答");
    assert_eq!(r09.len(), 20, "0x09 应答含 id 恰 20 字节");
    assert_eq!(r09[0], 0x09);
    assert_eq!(r09[1..], unhex("74e7d63a53350825001e00ee74d0bc00000000"));

    // 0x0B 不在内核探测三表里,但参考实现存储并应答它
    let r0b = served_feature_report(0x0B).expect("0x0B 应可应答");
    assert_eq!(r0b.len(), 41);
    assert_eq!(r0b[0], 0x0B);
    assert_eq!(
        r0b[1..],
        unhex("74e7d63a5335082500011e00ee74d0bc001e00ee74d0bc0000000000000000000000000000000000")
    );

    let r20 = served_feature_report(0x20).expect("0x20 必须可应答");
    assert_eq!(r20.len(), 65, "0x20 应答含 id 恰 65 字节");
    assert_eq!(r20[0], 0x20);
    assert_eq!(
        r20[1..],
        unhex(
            "4a756c202034203230323531303a33383a343003000b00110800002a001001014802000000000000000000030006000001000300101003000600000000000000"
        )
    );
}

#[test]
fn unknown_feature_report_number_has_no_answer() {
    // 未存储的 rnum 由中继以 -EINVAL 应答(空数据),这里只断言无表项
    assert!(served_feature_report(0x0C).is_none());
    assert!(served_feature_report(0x99).is_none());
}
