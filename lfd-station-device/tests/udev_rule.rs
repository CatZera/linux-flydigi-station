//! udev 规则金样本 + 语法校验(工单 08)。
//!
//! 规则授权非 root 访问:物理手柄的 hidraw(04b4:2412,四接口同 ID)、
//! XInput 模式的 usb 设备节点(045e:028e)、/dev/uhid,以及虚拟
//! DualSense(Edge)的 input 子设备。授权方式是
//! `TAG+="uaccess"`,消费它的是 systemd 自己的 73-seat-late.rules——
//! 所以规则文件名编号必须 < 73,编号 99- 的文件等于静默无效。
//!
//! 有 udevadm(≥254)时用 `udevadm verify` 做真实语法校验,工具缺失
//! 则跳过该检查。

use std::fs;
use std::path::PathBuf;
use std::process::Command;

use lfd_station_device::install::{UDEV_RULES_NAME, udev_rules};

#[test]
fn rule_file_is_numbered_below_73_where_seat_late_can_see_the_tag() {
    let prefix = UDEV_RULES_NAME.split('-').next().unwrap_or_default();
    let number: u32 = prefix
        .parse()
        .unwrap_or_else(|_| panic!("规则文件名应以数字编号开头,实际 {UDEV_RULES_NAME}"));
    assert!(
        number < 73,
        "uaccess tag 由 73-seat-late.rules 消费,编号必须 < 73,实际 {UDEV_RULES_NAME}"
    );
    assert!(UDEV_RULES_NAME.ends_with(".rules"));
}

#[test]
fn rule_grants_uaccess_to_pad_hidraw_uhid_and_virtual_ds_subdevices() {
    let rules = udev_rules();
    // 物理手柄 vendor 接口:四接口共用 VID:PID,hidraw 全量匹配
    assert!(
        rules.contains("KERNEL==\"hidraw*\""),
        "缺 hidraw 匹配:\n{rules}"
    );
    assert!(rules.contains("ATTRS{idVendor}==\"04b4\""));
    assert!(rules.contains("ATTRS{idProduct}==\"2412\""));
    // /dev/uhid:创建虚拟 DualSense 的入口
    assert!(rules.contains("KERNEL==\"uhid\""), "缺 uhid 匹配:\n{rules}");
    // 虚拟手柄子设备:0ce6=DualSense、0df2=Edge,只写一个会在切换仿真时
    // 静默失效(参考实现的实测教训)
    assert!(
        rules.contains("ATTRS{id/vendor}==\"054c\""),
        "缺 Sony vendor 匹配:\n{rules}"
    );
    assert!(
        rules.contains("ATTRS{id/product}==\"0ce6|0df2\""),
        "缺 DualSense|Edge 双 product 匹配:\n{rules}"
    );
    // 每条授权行都以 uaccess 收尾;hidraw/uhid/虚拟子设备至少三条
    let grants = udev_rules()
        .lines()
        .filter(|line| line.contains("TAG+=\"uaccess\""))
        .count();
    assert!(grants >= 3, "至少三条 uaccess 授权行,实际 {grants}");
}

#[test]
fn rule_grants_uaccess_to_xinput_mode_usb_nodes() {
    let rules = udev_rules();
    // XInput 模式下手柄整体呈现为 045e:028e 的 usb 设备,LCD 上传等直通
    // 命令走 /dev/bus/usb/ 节点而非 hidraw——缺这条则 daemon open() 报
    // EACCES(2026-11-04 实机首测)。manufacturer 匹配把授权收窄回 Flydigi:
    // 045e:028e 是通用 XInput 兼容 VID:PID,别家产品也用。
    let xinput = rules
        .lines()
        .filter(|line| !line.trim_start().starts_with('#'))
        .find(|line| line.contains("ATTRS{idVendor}==\"045e\""))
        .unwrap_or_else(|| panic!("缺 XInput usb 授权行:\n{rules}"));
    assert!(
        xinput.contains("SUBSYSTEM==\"usb\""),
        "XInput 行应匹配 usb 子系统:\n{xinput}"
    );
    assert!(
        xinput.contains("ATTRS{idProduct}==\"028e\""),
        "XInput 行应匹配 product 028e:\n{xinput}"
    );
    assert!(
        xinput.contains("ATTRS{manufacturer}==\"Flydigi\""),
        "XInput 行应以 manufacturer 收窄到 Flydigi:\n{xinput}"
    );
    assert!(
        xinput.contains("TAG+=\"uaccess\""),
        "XInput 行应打 uaccess 标签:\n{xinput}"
    );
}

#[test]
fn udevadm_verify_accepts_the_rule() {
    let Some(udevadm) = find_tool("udevadm") else {
        eprintln!("跳过:udevadm 不在 PATH,语法校验未运行");
        return;
    };
    let dir = std::env::temp_dir().join(format!("lfd-stationd-udev-verify-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join(UDEV_RULES_NAME);
    fs::write(&file, udev_rules()).unwrap();

    let output = Command::new(&udevadm)
        .arg("verify")
        .arg(&file)
        .output()
        .unwrap();
    let report = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let _ = fs::remove_dir_all(&dir);
    assert!(
        output.status.success(),
        "udevadm verify 应通过安装的规则:\n{report}"
    );
}

/// 在 PATH 里找工具;找不到返回 None(该检查尽力而为)。
fn find_tool(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(name))
        .find(|candidate| candidate.is_file())
}
