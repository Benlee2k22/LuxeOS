//! Waiting for events, and pipes that connect programs.

use alloc::collections::VecDeque;
use alloc::sync::Arc;
use alloc::vec::Vec;

use luxe_abi::Error;

use crate::sched::{self, Thread};
use crate::sync::SpinLock;
use crate::timer;

/// Threads that wait for the same thing.
pub struct WaitList(SpinLock<Vec<Arc<Thread>>>);

impl WaitList {
    pub const fn new() -> Self {
        Self(SpinLock::new(Vec::new()))
    }

    pub fn wake_all(&self) {
        let waiting = core::mem::take(&mut *self.0.lock());
        waiting.iter().for_each(|thread| sched::wake(thread));
    }

    fn add(&self, thread: &Arc<Thread>) {
        let mut waiting = self.0.lock();
        if !waiting.iter().any(|other| other.id == thread.id) {
            waiting.push(thread.clone());
        }
    }

    /// Sleeps until `ready` returns something. Fails if the program has to end.
    /// Whoever changes the condition must call `wake_all` afterwards.
    pub fn wait_for<T>(&self, ready: impl FnMut() -> Option<T>) -> Result<T, Error> {
        wait_for_any(&[self], None, ready)?.ok_or(Error::NotReady)
    }
}

/// Like `WaitList::wait_for`, for conditions that depend on several lists.
/// Returns `None` at the given time.
pub fn wait_for_any<T>(
    lists: &[&WaitList],
    until: Option<u64>,
    mut ready: impl FnMut() -> Option<T>,
) -> Result<Option<T>, Error> {
    if let Some(result) = ready() {
        return Ok(Some(result));
    }
    let thread = sched::current();
    let result = loop {
        lists.iter().for_each(|list| list.add(&thread));
        // Look again, in case it changed before we were on the lists.
        if let Some(result) = ready() {
            break Ok(Some(result));
        }
        if thread.process.as_ref().is_some_and(|process| process.is_stopping()) {
            break Err(Error::Closed);
        }
        if until.is_some_and(|until| timer::now() >= until) {
            break Ok(None);
        }
        sched::wait(until);
    };
    lists.iter().for_each(|list| list.0.lock().retain(|other| other.id != thread.id));
    result
}

/// Bytes on their way from one program to another.
struct Pipe {
    state: SpinLock<State>,
    changed: WaitList,
}

struct State {
    bytes: VecDeque<u8>,
    reader: bool,
    writer: bool,
}

const CAPACITY: usize = 64 * 1024;

pub struct PipeReader(Arc<Pipe>);
pub struct PipeWriter(Arc<Pipe>);

pub fn pipe() -> (PipeReader, PipeWriter) {
    let state = State { bytes: VecDeque::new(), reader: true, writer: true };
    let pipe = Arc::new(Pipe { state: SpinLock::new(state), changed: WaitList::new() });
    (PipeReader(pipe.clone()), PipeWriter(pipe))
}

impl PipeReader {
    /// Waits for bytes. Returns 0 when nobody can write any more.
    pub fn read(&self, into: &mut [u8]) -> Result<usize, Error> {
        if into.is_empty() {
            return Ok(0);
        }
        let read = self.0.changed.wait_for(|| {
            let mut state = self.0.state.lock();
            let count = state.bytes.len().min(into.len());
            into.iter_mut().zip(state.bytes.drain(..count)).for_each(|(to, from)| *to = from);
            (count > 0 || !state.writer).then_some(count)
        })?;
        self.0.changed.wake_all();
        Ok(read)
    }

    /// Whether `read` returns without waiting.
    pub fn is_ready(&self) -> bool {
        let state = self.0.state.lock();
        !state.bytes.is_empty() || !state.writer
    }

    pub fn changed(&self) -> &WaitList {
        &self.0.changed
    }
}

impl PipeWriter {
    /// Waits for room and writes everything.
    pub fn write(&self, from: &[u8]) -> Result<(), Error> {
        let mut rest = from;
        while !rest.is_empty() {
            let written = self.0.changed.wait_for(|| {
                let mut state = self.0.state.lock();
                if !state.reader {
                    return Some(Err(Error::Closed));
                }
                let count = rest.len().min(CAPACITY - state.bytes.len());
                state.bytes.extend(&rest[..count]);
                (count > 0).then_some(Ok(count))
            })??;
            rest = &rest[written..];
            self.0.changed.wake_all();
        }
        Ok(())
    }
}

impl Drop for PipeReader {
    fn drop(&mut self) {
        self.0.state.lock().reader = false;
        self.0.changed.wake_all();
    }
}

impl Drop for PipeWriter {
    fn drop(&mut self) {
        self.0.state.lock().writer = false;
        self.0.changed.wake_all();
    }
}
