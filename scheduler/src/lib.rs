//! Decides which thread runs next.
//!
//! Every thread has a virtual clock that advances while it runs. The thread
//! whose clock is furthest behind goes first, so all of them get a fair share.
//! The clocks of important threads run slower, which gives them more time. No
//! thread can be shut out completely.
//!
//! Only the decision is made here. Switching threads is the kernel's job.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::collections::BinaryHeap;
use core::cmp::Reverse;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Priority {
    /// Work that should only use spare time.
    Low,
    #[default]
    Normal,
    /// Things a person waits for, such as keyboard input.
    High,
}

impl Priority {
    /// How far the virtual clock advances in `time` on the real one.
    pub fn charge(self, time: u64) -> u64 {
        match self {
            Self::Low => time.saturating_mul(16),
            Self::Normal => time.saturating_mul(4),
            Self::High => time,
        }
    }
}

/// A thread that slept may start this much behind the others, in virtual time.
/// It reacts fast, but cannot save up unlimited time while asleep.
const HEAD_START: u64 = 20_000;

/// Threads that are ready to run but have no processor.
#[derive(Default)]
pub struct RunQueue {
    /// Virtual clock, order of arrival, thread number.
    waiting: BinaryHeap<Reverse<(u64, u64, u64)>>,
    arrivals: u64,
    /// The virtual clock of the thread that was taken last. Never goes back.
    now: u64,
}

impl RunQueue {
    pub const fn new() -> Self {
        Self { waiting: BinaryHeap::new(), arrivals: 0, now: 0 }
    }

    pub fn len(&self) -> usize {
        self.waiting.len()
    }

    pub fn is_empty(&self) -> bool {
        self.waiting.is_empty()
    }

    /// Adds a thread that has just become ready after waiting for something.
    /// Returns its corrected virtual clock.
    pub fn wake(&mut self, thread: u64, clock: u64) -> u64 {
        let clock = clock.max(self.now.saturating_sub(HEAD_START));
        self.put_back(thread, clock);
        clock
    }

    /// Adds a thread that was running until now.
    pub fn put_back(&mut self, thread: u64, clock: u64) {
        self.arrivals += 1;
        self.waiting.push(Reverse((clock, self.arrivals, thread)));
    }

    /// Takes the thread that should run next.
    pub fn take(&mut self) -> Option<u64> {
        let Reverse((clock, _, thread)) = self.waiting.pop()?;
        self.now = self.now.max(clock);
        Some(thread)
    }

    /// The virtual clock of the thread that would be taken next.
    pub fn next_clock(&self) -> Option<u64> {
        self.waiting.peek().map(|Reverse((clock, ..))| *clock)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs busy threads on one processor and returns the time each one got.
    fn simulate(priorities: &[Priority], slices: usize) -> Vec<u64> {
        const SLICE: u64 = 5000;
        let mut queue = RunQueue::new();
        let mut clocks = vec![0; priorities.len()];
        let mut time = vec![0; priorities.len()];
        for id in 0..priorities.len() {
            queue.wake(id as u64, 0);
        }
        for _ in 0..slices {
            let id = queue.take().unwrap() as usize;
            time[id] += SLICE;
            clocks[id] += priorities[id].charge(SLICE);
            queue.put_back(id as u64, clocks[id]);
        }
        time
    }

    #[test]
    fn equal_threads_get_equal_time() {
        let time = simulate(&[Priority::Normal; 7], 7000);
        assert!(time.iter().all(|&t| t == time[0]), "{time:?}");
    }

    #[test]
    fn priorities_shift_time_but_never_starve() {
        let time = simulate(&[Priority::High, Priority::Normal, Priority::Low], 21_000);
        let total: u64 = time.iter().sum();
        let share = |t: u64| (t * 100 / total) as i64;
        // 16 : 4 : 1.
        assert!((share(time[0]) - 76).abs() <= 1, "{time:?}");
        assert!((share(time[1]) - 19).abs() <= 1, "{time:?}");
        assert!(time[2] > 0);
    }

    #[test]
    fn a_sleeper_goes_first_but_cannot_hoard_time() {
        let mut queue = RunQueue::new();
        queue.put_back(1, 1_000_000);
        assert_eq!(queue.take(), Some(1));
        queue.put_back(1, 1_005_000);
        let clock = queue.wake(2, 0);
        assert_eq!(clock, 1_000_000 - HEAD_START);
        assert_eq!(queue.take(), Some(2));
    }

    #[test]
    fn ties_go_in_order_of_arrival() {
        let mut queue = RunQueue::new();
        for id in [5, 3, 9] {
            queue.put_back(id, 7);
        }
        assert_eq!([queue.take(), queue.take(), queue.take()], [Some(5), Some(3), Some(9)]);
        assert!(queue.is_empty());
    }
}
