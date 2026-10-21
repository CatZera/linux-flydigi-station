//! rate 接缝(M4-3 工单 01):中继报文率计数。
//!
//! 时间戳由调用方注入(毫秒、单调),计数器本身无时钟——测试不睡真
//! 时间。语义:rate(now) 统计窗口 (now−window, now] 内的事件数;
//! 窗口外的事件在记录时即被修剪(内存有界,1000 Hz 流也只有 1 秒的
//! 时间戳在册)。

use lfd_stationd::rate::RateCounter;

#[test]
fn counts_only_events_inside_the_trailing_window() {
    let mut counter = RateCounter::new(1000);
    for t in [1000, 1100, 1200, 1900, 2000] {
        counter.record(t);
    }
    // (2050−1000, 2050] = (1050, 2050]:1100/1200/1900/2000 命中,1000 过期
    assert_eq!(counter.rate(2050), 4);
    // 再前进一步,1100 也滑出窗口
    assert_eq!(counter.rate(2151), 3);
}

#[test]
fn a_full_thousand_hz_second_reports_exactly_one_thousand() {
    let mut counter = RateCounter::new(1000);
    for t in 0..=1000 {
        counter.record(t);
    }
    // (1000−1000, 1000] = (0, 1000]:恰 1000 个时间戳
    assert_eq!(counter.rate(1000), 1000);
}

#[test]
fn stale_events_are_pruned_from_memory() {
    let mut counter = RateCounter::new(1000);
    for t in 0..5000 {
        counter.record(t);
    }
    assert_eq!(counter.rate(4999), 1000);
    assert!(
        counter.retained() <= 1001,
        "窗口外时间戳必须被修剪(在册 {})",
        counter.retained()
    );
}

#[test]
fn idle_counter_reports_zero_without_events() {
    let counter = RateCounter::new(1000);
    assert_eq!(counter.rate(0), 0);
    assert_eq!(counter.rate(123456), 0);
}

#[test]
fn a_fresh_counters_first_event_at_zero_is_not_dropped() {
    // 时钟从 0 起的新会话(注入假钟/进程刚启动):窗口未满时全部在窗内
    let mut counter = RateCounter::new(1000);
    for t in 0..5 {
        counter.record(t);
    }
    assert_eq!(counter.rate(4), 5, "now < window 时所有事件都在窗口内");
}
