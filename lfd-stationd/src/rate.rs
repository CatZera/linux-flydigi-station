//! 滑动窗口事件率(M4-3 工单 01):中继每秒报文数的来源。
//!
//! 时间戳由调用方注入(毫秒、单调)——计数器本身无时钟,主循环喂
//! 真实单调钟,测试喂脚本时间。窗口外的事件在写入时即修剪,内存有界
//! (1000 Hz 流也只在册 1 秒的时间戳)。

use std::collections::VecDeque;

/// 一个滑动窗口计数器:`rate(now)` = (now−window, now] 内的事件数。
pub struct RateCounter {
    window_ms: u64,
    events: VecDeque<u64>,
}

impl RateCounter {
    /// 按窗口长度(毫秒)构造。
    pub fn new(window_ms: u64) -> Self {
        Self {
            window_ms,
            events: VecDeque::new(),
        }
    }

    /// 记录一次发生在 `now_ms` 的事件,并修剪窗口外的旧时间戳。
    pub fn record(&mut self, now_ms: u64) {
        self.events.push_back(now_ms);
        self.prune(now_ms);
    }

    /// 当前窗口内的事件数(询问时刻的瞬时速率)。
    ///
    /// 判据 `t + window > now`(不走饱和减法):事件恰在 `now = t+window`
    /// 时过期;时钟从 0 起的新计数器不会丢首帧。
    pub fn rate(&self, now_ms: u64) -> u64 {
        self.events
            .iter()
            .filter(|&&t| t + self.window_ms > now_ms)
            .count() as u64
    }

    /// 在册时间戳数(修剪行为的观测口)。
    pub fn retained(&self) -> usize {
        self.events.len()
    }

    /// 修剪:丢弃已过期(`t + window <= now`)的时间戳,与 [`Self::rate`]
    /// 的过期时刻一致。
    fn prune(&mut self, now_ms: u64) {
        while self
            .events
            .front()
            .is_some_and(|&t| t + self.window_ms <= now_ms)
        {
            self.events.pop_front();
        }
    }
}
