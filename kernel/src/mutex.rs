use alloc::collections::VecDeque;
use alloc::sync::Arc;
use core::cell::UnsafeCell;
use core::ops::{Deref, DerefMut};

use crate::arch::interrupts;
use crate::sched::{self, Thread};
use crate::sync::SpinLock;

/// A lock whose waiting threads sleep. Meant for work that can take long, such
/// as reading from a disk. Interrupt handlers must not use it.
pub struct Mutex<T> {
    state: SpinLock<State>,
    value: UnsafeCell<T>,
}

struct State {
    held: bool,
    waiting: VecDeque<Arc<Thread>>,
}

// SAFETY: the lock lets only one thread reach the value at a time, so sharing
// the lock is as safe as sending the value.
unsafe impl<T: Send> Sync for Mutex<T> {}

pub struct MutexGuard<'a, T>(&'a Mutex<T>);

impl<T> Mutex<T> {
    pub const fn new(value: T) -> Self {
        let state = State { held: false, waiting: VecDeque::new() };
        Self { state: SpinLock::new(state), value: UnsafeCell::new(value) }
    }

    pub fn lock(&self) -> MutexGuard<'_, T> {
        assert!(interrupts::are_enabled(), "a thread that holds a spin lock must not sleep");
        let mut thread = None;
        loop {
            {
                let mut state = self.state.lock();
                if !state.held {
                    state.held = true;
                    return MutexGuard(self);
                }
                if let Some(thread) = &thread
                    && !state.waiting.iter().any(|other| Arc::ptr_eq(other, thread))
                {
                    state.waiting.push_back(thread.clone());
                }
            }
            // Waits can end early, so look again after each.
            if thread.is_some() {
                sched::wait(None);
            } else {
                thread = Some(sched::current());
            }
        }
    }
}

impl<T> Deref for MutexGuard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        // SAFETY: this guard holds the lock.
        unsafe { &*self.0.value.get() }
    }
}

impl<T> DerefMut for MutexGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: this guard holds the lock, and `&mut self` makes it unique.
        unsafe { &mut *self.0.value.get() }
    }
}

impl<T> Drop for MutexGuard<'_, T> {
    fn drop(&mut self) {
        let next = {
            let mut state = self.0.state.lock();
            state.held = false;
            state.waiting.pop_front()
        };
        if let Some(thread) = next {
            sched::wake(&thread);
        }
    }
}
