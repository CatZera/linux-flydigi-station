//! 设备属主仲裁:CLI 与守护进程对物理设备命令通道的独占约定。
//!
//! 机制是对约定锁文件 `flock(LOCK_EX|LOCK_NB)`:持锁期间其他进程
//! 的第二次申请立刻失败(而非阻塞等待);进程退出时内核自动释放,
//! 不存在陈旧锁。详见 docs/arbitration.md。

use std::io;
use std::path::PathBuf;

use lfd_station_device::arbitration::DeviceClaim;

fn lock_path(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "lfd-stationd-claim-test-{tag}-{}",
        std::process::id()
    ))
}

#[test]
fn second_claim_while_held_is_refused_immediately() {
    let path = lock_path("exclusive");
    let _first = DeviceClaim::try_claim_at(&path).expect("第一个申请必须成功");

    let second = DeviceClaim::try_claim_at(&path);
    let err = second.expect_err("持锁期间第二个申请必须被拒绝");
    // 立刻失败(WouldBlock),不是阻塞等待后超时
    assert_eq!(err.kind(), io::ErrorKind::WouldBlock);
}

#[test]
fn claim_is_released_on_drop_so_a_later_process_can_take_it() {
    let path = lock_path("release");

    {
        let _held = DeviceClaim::try_claim_at(&path).expect("申请必须成功");
        // 离开作用域即释放(flock 随 fd 关闭由内核释放)
    }

    let reclaimed = DeviceClaim::try_claim_at(&path);
    reclaimed.expect("释放后必须能再次申请");
}

#[test]
fn same_process_claims_on_separate_open_files_also_conflict() {
    // flock 挂在打开文件描述上:同进程两次独立 open 的锁也互斥,
    // 这正是 CLI(另一个打开)与守护进程(又一个打开)的竞争形态。
    let path = lock_path("inproc");
    let first = DeviceClaim::try_claim_at(&path).unwrap();
    let second = DeviceClaim::try_claim_at(&path);
    assert_eq!(
        second.unwrap_err().kind(),
        io::ErrorKind::WouldBlock,
        "同进程两个独立句柄也必须互斥"
    );
    drop(first);
}

#[test]
fn unrelated_lock_files_do_not_interfere() {
    let a = DeviceClaim::try_claim_at(lock_path("a")).unwrap();
    let _b = DeviceClaim::try_claim_at(lock_path("b")).expect("不同锁文件互不干扰");
    drop(a);
}
