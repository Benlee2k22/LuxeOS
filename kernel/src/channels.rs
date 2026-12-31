//! Messages between programs.
//!
//! A program offers a service under a name. Others connect to it and get a
//! channel, which carries messages in both directions. Messages can hand over
//! shared memory. Sending never waits, so nobody can hold up a service.

use alloc::collections::VecDeque;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering};

use luxe_abi::Error;

use crate::memory::SharedMemory;
use crate::streams::WaitList;
use crate::sync::SpinLock;

/// Messages that wait on one side. More are refused.
const LONGEST_QUEUE: usize = 256;
/// Programs that wait for a service to accept them.
const MOST_WAITING: usize = 64;

pub struct Message {
    pub bytes: Vec<u8>,
    pub shared: Option<Arc<SharedMemory>>,
}

/// What both ends of a channel share. Each side has a number, 0 or 1.
struct Pair {
    /// Messages for each side.
    queues: [SpinLock<VecDeque<Message>>; 2],
    /// Whether each side still exists.
    open: [AtomicBool; 2],
    /// Wakes whoever waits on each side.
    changed: [WaitList; 2],
}

/// One end of a channel.
pub struct Channel {
    pair: Arc<Pair>,
    side: usize,
}

fn channel() -> (Channel, Channel) {
    let pair = Arc::new(Pair {
        queues: [const { SpinLock::new(VecDeque::new()) }; 2],
        open: [const { AtomicBool::new(true) }; 2],
        changed: [const { WaitList::new() }; 2],
    });
    (Channel { pair: pair.clone(), side: 0 }, Channel { pair, side: 1 })
}

impl Channel {
    pub fn send(&self, message: Message) -> Result<(), Error> {
        let other = 1 - self.side;
        if !self.pair.open[other].load(Ordering::SeqCst) {
            return Err(Error::Closed);
        }
        {
            let mut queue = self.pair.queues[other].lock();
            if queue.len() >= LONGEST_QUEUE {
                drop(queue);
                return Err(Error::NotReady);
            }
            queue.push_back(message);
        }
        self.pair.changed[other].wake_all();
        Ok(())
    }

    /// Takes the next message, if there is one that is not longer than `limit`.
    pub fn receive(&self, limit: usize) -> Result<Message, Error> {
        // Look first, in case the last message arrives in between.
        let closed = !self.pair.open[1 - self.side].load(Ordering::SeqCst);
        let mut queue = self.pair.queues[self.side].lock();
        match queue.front() {
            Some(message) if message.bytes.len() > limit => Err(Error::BadValue),
            Some(_) => queue.pop_front().ok_or(Error::NotReady),
            None if closed => Err(Error::Closed),
            None => Err(Error::NotReady),
        }
    }

    /// Whether `receive` has something to say.
    pub fn is_ready(&self) -> bool {
        !self.pair.queues[self.side].lock().is_empty()
            || !self.pair.open[1 - self.side].load(Ordering::SeqCst)
    }

    pub fn changed(&self) -> &WaitList {
        &self.pair.changed[self.side]
    }
}

impl Drop for Channel {
    fn drop(&mut self) {
        self.pair.open[self.side].store(false, Ordering::SeqCst);
        // Messages can hold memory, which must go back without the lock.
        let unread = core::mem::take(&mut *self.pair.queues[self.side].lock());
        drop(unread);
        self.pair.changed[1 - self.side].wake_all();
    }
}

struct Service {
    name: String,
    waiting: SpinLock<VecDeque<Channel>>,
    changed: WaitList,
}

static SERVICES: SpinLock<Vec<Arc<Service>>> = SpinLock::new(Vec::new());

/// The right to accept connections to a service. The service ends with it.
pub struct Listener(Arc<Service>);

/// Offers a service under a name that nobody uses yet.
pub fn serve(name: String) -> Result<Listener, Error> {
    let waiting = SpinLock::new(VecDeque::new());
    let service = Arc::new(Service { name, waiting, changed: WaitList::new() });
    let mut services = SERVICES.lock();
    if services.iter().any(|other| other.name == service.name) {
        drop(services);
        return Err(Error::AlreadyExists);
    }
    services.push(service.clone());
    Ok(Listener(service))
}

pub fn connect(name: &str) -> Result<Channel, Error> {
    let found = SERVICES.lock().iter().find(|service| service.name == name).cloned();
    let service = found.ok_or(Error::NotFound)?;
    let (ours, theirs) = channel();
    let mut waiting = service.waiting.lock();
    if waiting.len() >= MOST_WAITING {
        drop(waiting);
        return Err(Error::NotReady);
    }
    waiting.push_back(theirs);
    drop(waiting);
    service.changed.wake_all();
    Ok(ours)
}

impl Listener {
    pub fn accept(&self) -> Result<Channel, Error> {
        self.0.waiting.lock().pop_front().ok_or(Error::NotReady)
    }

    pub fn is_ready(&self) -> bool {
        !self.0.waiting.lock().is_empty()
    }

    pub fn changed(&self) -> &WaitList {
        &self.0.changed
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        SERVICES.lock().retain(|service| !Arc::ptr_eq(service, &self.0));
        let waiting = core::mem::take(&mut *self.0.waiting.lock());
        drop(waiting);
    }
}
