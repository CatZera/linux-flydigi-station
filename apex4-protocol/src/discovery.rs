//! 设备发现所依据的报表描述符事实。
//!
//! Apex 4 在 DInput 模式下以 `04b4:2412` 暴露四个 HID 接口,四个接口
//! 共用同一 VID:PID;有线与 2.4G 底座的产品字符串又不同("Flydigi APEX 4"
//! 对 "Flydigi VADER3")。因此两者都不能作为匹配依据,唯一的可靠标志是
//! vendor 接口(接口 2,承载 IMU 输入流与命令通道)的报表描述符以
//! Usage Page `0xFFA0` 起头,即字节序列 `06 a0 ff`。
//! 事实来源:flydigi-apex4-linux `docs/PROTOCOL.md` "Interfaces"。

/// DInput vendor 接口报表描述符的前缀:`06 a0 ff` = Usage Page `0xFFA0`。
pub const VENDOR_USAGE_PAGE_PREFIX: [u8; 3] = [0x06, 0xa0, 0xff];

/// 判断一份 hidraw 报表描述符是否属于 Apex 4 的 DInput vendor 接口。
pub fn is_dinput_vendor_descriptor(descriptor: &[u8]) -> bool {
    descriptor.starts_with(&VENDOR_USAGE_PAGE_PREFIX)
}
