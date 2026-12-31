//! Threads and the scheduler.
//!
//! One lock protects everything here. A processor holds it while it switches,
//! so nobody can continue a thread that is still running on its own stack.
//!
//! There is no regular tick. A processor sets its timer for the end of the
//! current time slice, but only if another thread is waiting, or for the next
//! thread that wants to wake up.

use alloc::boxed::Box;
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicU64, Ordering};

pub use luxe_scheduler::Priority;
use luxe_scheduler::RunQueue;

use crate::arch::percpu::{self, PerCpu};
use crate::arch::switch::{self, FloatState};
use crate::arch::{apic, clock, interrupts, paging};
use crate::memory::{self, KernelStack};
use crate::process::{self, Process};
use crate::sync::SpinLock;
use crate::timer;

/// How long a thread runs while others wait, in microseconds.
const TIME_SLICE: u64 = 5_000;

/// What a new thread does.
pub enum Work {
    Kernel(Box<dyn FnOnce() + Send>),
    /// Continue in the program at this address.
    Program {
        code: u64,
        stack: u64,
        value: u64,
    },
}

pub struct Thread {
    pub id: u64,
    /// `None` for threads of the kernel itself.
    pub process: Option<Arc<Process>>,
    priority: Priority,
    /// `None` for the first idle thread, which runs on the boot stack.
    stack: Option<KernelStack>,
    /// The stack pointer while the thread is not running.
    saved_stack: AtomicU64,
    /// Program registers while the thread is not running.
    float: UnsafeCell<FloatState>,
    work: SpinLock<Option<Work>>,
}

// SAFETY: `float` is only used during a switch, by the processor that runs the
// thread and holds the scheduler lock. Everything else is safe to share.
unsafe impl Sync for Thread {}
// SAFETY: as above.
unsafe impl Send for Thread {}

#[derive(Clone, Copy, PartialEq)]
enum State {
    Ready,
    Running,
    /// Until something wakes it, or until the given time on a processor.
    Waiting(Option<(u64, usize)>),
}

struct Slot {
    thread: Arc<Thread>,
    state: State,
    /// Virtual clock, see `luxe_scheduler`.
    clock: u64,
    /// Time stamp when it started to run.
    since: u64,
    /// Time stamp counts it has run in total.
    ran: u64,
    /// It was woken while it was not waiting. The next wait ends at once.
    woken: bool,
}

struct Processor {
    data: &'static PerCpu,
    idle: u64,
    current: u64,
    /// Threads that wake up on this processor: time and number.
    sleepers: BTreeSet<(u64, u64)>,
    /// End of the time slice, if other threads are waiting.
    slice_end: Option<u64>,
    /// Has been told to look for work and has not done so yet.
    notified: bool,
}

struct Scheduler {
    threads: BTreeMap<u64, Slot>,
    queue: RunQueue,
    processors: Vec<Processor>,
    /// Idle threads for processors that are about to start.
    prepared: Vec<Arc<Thread>>,
    ended: Vec<Arc<Thread>>,
    /// While the computer sleeps: threads of programs that would run.
    frozen: Option<Vec<u64>>,
    cleaner: Option<Arc<Thread>>,
}

static SCHEDULER: SpinLock<Option<Scheduler>> = SpinLock::new(None);
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

impl Thread {
    fn new(
        priority: Priority,
        process: Option<Arc<Process>>,
        stack: Option<KernelStack>,
        work: Option<Work>,
    ) -> Arc<Self> {
        let top = stack.as_ref().map(KernelStack::top);
        // SAFETY: the stack is new, and `top` is its aligned upper end.
        let saved = top.map_or(0, |top| unsafe { switch::prepare_stack(top, begin) });
        Arc::new(Self {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            process,
            priority,
            stack,
            saved_stack: AtomicU64::new(saved),
            float: UnsafeCell::new(FloatState::new()),
            work: SpinLock::new(work),
        })
    }
}

impl Processor {
    fn is_idle(&self) -> bool {
        self.current == self.idle
    }
}

impl Scheduler {
    fn add(&mut self, thread: Arc<Thread>, state: State) {
        let id = thread.id;
        let slot = Slot { thread, state, clock: 0, since: clock::ticks(), ran: 0, woken: false };
        self.threads.insert(id, slot);
    }

    /// Puts a thread in the queue. `notify_processor` should follow.
    fn make_ready(&mut self, id: u64) {
        let Some(slot) = self.threads.get_mut(&id) else { return };
        slot.state = State::Ready;
        if let Some(frozen) = self.frozen.as_mut().filter(|_| slot.thread.process.is_some()) {
            return frozen.push(id);
        }
        slot.clock = self.queue.wake(id, slot.clock);
    }

    /// Keeps all programs from running. Those that run now stop when their processor
    /// looks at the queue.
    fn freeze(&mut self) {
        let waiting: Vec<u64> = core::iter::from_fn(|| self.queue.take()).collect();
        self.frozen.get_or_insert_default();
        waiting.into_iter().for_each(|id| self.make_ready(id));
        for processor in &mut self.processors {
            processor.notified = true;
            apic::interrupt(processor.data, interrupts::RESCHEDULE);
        }
    }

    fn unfreeze(&mut self) {
        for id in self.frozen.take().unwrap_or_default() {
            self.make_ready(id);
            self.notify_processor();
        }
    }

    /// Makes sure that some processor looks at the queue: an idle one, or one
    /// that has not planned to share its time yet. If neither exists, all of
    /// them will look at the end of their time slices.
    fn notify_processor(&mut self) {
        let free = |p: &&mut Processor| !p.notified && p.is_idle();
        let unshared = |p: &&mut Processor| !p.notified && p.slice_end.is_none();
        let chosen = match self.processors.iter_mut().find(free) {
            Some(processor) => Some(processor),
            None => self.processors.iter_mut().find(unshared),
        };
        if let Some(processor) = chosen {
            processor.notified = true;
            apic::interrupt(processor.data, interrupts::RESCHEDULE);
        }
    }

    fn wake(&mut self, id: u64) {
        let Some(slot) = self.threads.get_mut(&id) else { return };
        match slot.state {
            State::Waiting(until) => {
                if let Some((time, processor)) = until {
                    self.processors[processor].sleepers.remove(&(time, id));
                }
                self.make_ready(id);
            }
            _ => slot.woken = true,
        }
    }
}

/// What the current thread wants.
#[derive(Clone, Copy, PartialEq)]
enum Request {
    /// Continue, unless it is another thread's turn.
    Continue,
    /// Let others go first.
    Yield,
    Wait(Option<u64>),
    End,
}

/// Turns the running code into the idle thread of the first processor.
///
/// # Safety
///
/// May be called once, on the boot stack, before any thread exists.
pub unsafe fn init() {
    let idle = Thread::new(Priority::Low, None, None, None);
    let mut scheduler = Scheduler {
        threads: BTreeMap::new(),
        queue: RunQueue::new(),
        processors: Vec::with_capacity(percpu::MAX),
        prepared: Vec::new(),
        ended: Vec::new(),
        frozen: None,
        cleaner: None,
    };
    add_processor(&mut scheduler, idle);
    *SCHEDULER.lock() = Some(scheduler);
    let cleaner = spawn(Priority::Normal, clean_up);
    with(|s| s.cleaner = Some(cleaner));
}

fn add_processor(scheduler: &mut Scheduler, idle: Arc<Thread>) {
    let data = percpu::this();
    data.current.store(Arc::as_ptr(&idle).cast_mut(), Ordering::Release);
    let id = idle.id;
    scheduler.add(idle, State::Running);
    scheduler.processors.push(Processor {
        data,
        idle: id,
        current: id,
        sleepers: BTreeSet::new(),
        slice_end: None,
        notified: false,
    });
    percpu::joined();
}

/// Prepares the idle thread for a processor that will start on `stack`.
pub fn prepare_processor(index: usize, stack: KernelStack) {
    let idle = Thread::new(Priority::Low, None, Some(stack), None);
    with(|s| {
        assert!(s.processors.len() == index, "processors must start one after another");
        s.prepared.clear();
        s.prepared.push(idle);
    });
}

/// The idle state of a processor. A new one joins the scheduler here.
pub fn run_idle() -> ! {
    let this = percpu::this();
    with(|s| {
        if s.processors.len() == this.index {
            let idle = s.prepared.pop().expect("no idle thread was prepared");
            add_processor(s, idle);
        }
    });
    reschedule();
    interrupts::disable();
    loop {
        // Threads run inside the interrupts that end this sleep.
        interrupts::sleep();
        this.wake_ups.fetch_add(1, Ordering::Relaxed);
    }
}

fn with<R>(action: impl FnOnce(&mut Scheduler) -> R) -> R {
    action(SCHEDULER.lock().as_mut().expect("the scheduler has not started"))
}

/// Starts a thread of the kernel itself.
pub fn spawn(priority: Priority, work: impl FnOnce() + Send + 'static) -> Arc<Thread> {
    start(priority, None, Work::Kernel(Box::new(work))).expect("no memory for a kernel thread")
}

/// Starts a thread. Returns `None` if there is no memory for its stack.
pub fn start(priority: Priority, process: Option<Arc<Process>>, work: Work) -> Option<Arc<Thread>> {
    let stack = KernelStack::new(memory::STACK_PAGES)?;
    let thread = Thread::new(priority, process, Some(stack), Some(work));
    with(|s| {
        s.add(thread.clone(), State::Ready);
        s.make_ready(thread.id);
        s.notify_processor();
    });
    Some(thread)
}

/// The first code of every new thread. The scheduler lock is still held by the
/// switch that led here.
extern "sysv64" fn begin() -> ! {
    // SAFETY: this processor took the lock before the switch, and the code that
    // did so continues without a guard.
    unsafe { SCHEDULER.force_unlock() };
    interrupts::enable();
    let work = current().work.lock().take();
    match work {
        Some(Work::Kernel(work)) => {
            work();
            end()
        }
        Some(Work::Program { code, stack, value }) => {
            process::end_if_stopped();
            // SAFETY: the switch to this thread activated the program's address
            // space, kernel stack and float state. `Process::start_thread`
            // checked the address.
            unsafe { switch::enter_program(code, stack, value) }
        }
        None => end(),
    }
}

pub fn current() -> Arc<Thread> {
    let interrupts_were_on = interrupts::disable();
    let thread = percpu::this().current.load(Ordering::Acquire);
    assert!(!thread.is_null(), "no thread is running yet");
    // SAFETY: the scheduler keeps a reference to every running thread, so the
    // pointer from `Arc::as_ptr` is valid. The count goes up for the new one.
    let thread = unsafe {
        Arc::increment_strong_count(thread);
        Arc::from_raw(thread)
    };
    if interrupts_were_on {
        interrupts::enable();
    }
    thread
}

/// Gives another thread the processor if it is its turn. Interrupt handlers
/// call this last.
pub fn reschedule() {
    switch_threads(Request::Continue);
}

pub fn yield_now() {
    switch_threads(Request::Yield);
}

/// Waits until `wake` or until the given time. Can return early, so callers
/// check their condition again.
pub fn wait(until: Option<u64>) {
    switch_threads(Request::Wait(until));
}

pub fn sleep(micros: u64) {
    let end = timer::now().saturating_add(micros);
    while timer::now() < end {
        wait(Some(end));
    }
}

pub fn wake(thread: &Thread) {
    with(|s| {
        s.wake(thread.id);
        if !s.queue.is_empty() {
            s.notify_processor();
        }
    });
}

/// Lets all programs stand still, or go on. Threads of the kernel keep running.
pub fn set_frozen(frozen: bool) {
    with(|s| if frozen { s.freeze() } else { s.unfreeze() });
}

pub fn end() -> ! {
    switch_threads(Request::End);
    unreachable!("an ended thread continued");
}

fn switch_threads(request: Request) {
    let interrupts_were_on = interrupts::disable();
    let mut guard = SCHEDULER.lock();
    let Some(scheduler) = guard.as_mut() else {
        drop(guard);
        if interrupts_were_on {
            interrupts::enable();
        }
        return;
    };
    let this = percpu::this();
    if let Some((from, to)) = choose(scheduler, this, request) {
        // The lock stays closed until the next thread has left this function or
        // `begin`.
        core::mem::forget(guard);
        // SAFETY: interrupts are off and the lock is held. Both threads exist:
        // `to` is listed, and `from` is either listed or in `ended`, which
        // nobody can empty before the lock opens.
        unsafe {
            prepare_switch(this, &*from, &*to);
            switch::switch((*from).saved_stack.as_ptr(), (*to).saved_stack.load(Ordering::Relaxed));
            // Some time later, perhaps on another processor.
            SCHEDULER.force_unlock();
        }
    } else {
        drop(guard);
    }
    if interrupts_were_on {
        interrupts::enable();
    }
}

/// Decides what this processor does next and sets its timer. Returns the old
/// and the new thread if they differ.
fn choose(
    s: &mut Scheduler,
    this: &'static PerCpu,
    request: Request,
) -> Option<(*const Thread, *const Thread)> {
    let index = this.index;
    let now = timer::now();
    let stamp = clock::ticks();
    s.processors[index].notified = false;

    // Charge the current thread for its time.
    let old = s.processors[index].current;
    let was_idle = s.processors[index].is_idle();
    let slot = s.threads.get_mut(&old).expect("the running thread is not listed");
    let used = stamp.saturating_sub(slot.since);
    slot.since = stamp;
    slot.ran += used;
    slot.clock += slot.thread.priority.charge(timer::micros(used));
    if let Some(process) = &slot.thread.process {
        process.charge(used);
    }
    let old_thread = Arc::as_ptr(&slot.thread);
    let old_clock = slot.clock;

    while let Some(&(time, id)) = s.processors[index].sleepers.first() {
        if time > now {
            break;
        }
        s.processors[index].sleepers.pop_first();
        s.make_ready(id);
    }

    if request == Request::End {
        let slot = s.threads.remove(&old).expect("the running thread is not listed");
        s.ended.push(slot.thread);
        if let Some(cleaner) = s.cleaner.as_ref().map(|cleaner| cleaner.id) {
            s.wake(cleaner);
        }
    }

    let must_freeze =
        s.frozen.is_some() && s.threads.get(&old).is_some_and(|slot| slot.thread.process.is_some());
    let slice_over = s.processors[index].slice_end.is_some_and(|end| end <= now);
    let stays = match request {
        Request::End => false,
        Request::Wait(until) => {
            let slot = s.threads.get_mut(&old).expect("the running thread is not listed");
            if core::mem::take(&mut slot.woken) || until.is_some_and(|time| time <= now) {
                true
            } else {
                slot.state = State::Waiting(until.map(|time| (time, index)));
                if let Some(time) = until {
                    s.processors[index].sleepers.insert((time, old));
                }
                false
            }
        }
        _ if was_idle => s.queue.is_empty(),
        _ if must_freeze => false,
        Request::Yield => s.queue.is_empty(),
        // Another thread takes over at the end of the slice, or at once if it
        // is far behind, as after a wait.
        Request::Continue => s.queue.next_clock().is_none_or(|next| {
            next >= old_clock
                || !slice_over && next + Priority::Normal.charge(TIME_SLICE) > old_clock
        }),
    };

    let mut new = old;
    if !stays {
        if matches!(request, Request::Continue | Request::Yield) && !was_idle {
            let slot = s.threads.get_mut(&old).expect("the running thread is not listed");
            slot.state = State::Ready;
            match &mut s.frozen {
                Some(frozen) if must_freeze => frozen.push(old),
                _ => s.queue.put_back(old, old_clock),
            }
        }
        new = s.queue.take().unwrap_or(s.processors[index].idle);
    }

    let queue_empty = s.queue.is_empty();
    let processor = &mut s.processors[index];
    processor.current = new;
    processor.slice_end = if queue_empty || processor.is_idle() {
        None
    } else if new == old && !slice_over {
        processor.slice_end.or(Some(now + TIME_SLICE))
    } else {
        Some(now + TIME_SLICE)
    };
    let next_sleeper = processor.sleepers.first().map(|&(time, _)| time);
    match (processor.slice_end, next_sleeper) {
        (Some(a), Some(b)) => timer::wake_at(a.min(b)),
        (Some(a), None) | (None, Some(a)) => timer::wake_at(a),
        (None, None) => timer::stop(),
    }

    let slot = s.threads.get_mut(&new).expect("the next thread is not listed");
    slot.state = State::Running;
    slot.since = stamp;
    let new_thread = Arc::as_ptr(&slot.thread);
    // Work that is left over may be for an idle processor.
    if !queue_empty {
        s.notify_processor();
    }
    (new != old).then_some((old_thread, new_thread))
}

/// # Safety
///
/// Both threads must be alive, `from` must be running on this processor with
/// interrupts off, and `to` must be about to run on it.
unsafe fn prepare_switch(this: &PerCpu, from: &Thread, to: &Thread) {
    // SAFETY: guaranteed by the caller. Only this processor uses the float
    // areas of the two threads now. The root of a program stays valid while a
    // thread of it is listed, and it is left before the thread can go away.
    unsafe {
        if from.process.is_some() {
            (*from.float.get()).save();
        }
        let root = to.process.as_ref().map_or(paging::kernel_root(), |p| p.root());
        if paging::root() != root {
            paging::activate(root);
        }
        if to.process.is_some() {
            (*to.float.get()).restore();
        }
        if let Some(stack) = &to.stack {
            this.set_kernel_stack(stack.top());
        }
    }
    this.current.store((&raw const *to).cast_mut(), Ordering::Release);
}

/// Frees threads that have ended. They cannot do it themselves, because they
/// still use their stack until the last moment.
fn clean_up() {
    loop {
        let ended = with(|s| core::mem::take(&mut s.ended));
        if ended.is_empty() {
            wait(None);
        }
        drop(ended);
    }
}

/// Whether all threads that have ended are gone, including their memory.
pub fn is_clean() -> bool {
    with(|s| {
        let state = s.cleaner.as_ref().and_then(|c| s.threads.get(&c.id)).map(|slot| slot.state);
        s.ended.is_empty() && matches!(state, Some(State::Waiting(_)))
    })
}

pub struct Usage {
    /// Threads of the kernel and of programs, without the idle ones.
    pub threads: usize,
    /// Microseconds that all processors together were idle.
    pub idle: u64,
    /// Times a processor left its idle state.
    #[cfg_attr(not(feature = "input-test"), expect(dead_code))]
    pub wake_ups: u64,
}

pub fn usage() -> Usage {
    let idle = with(|s| {
        let stamp = clock::ticks();
        let time = |p: &Processor| {
            let slot = &s.threads[&p.idle];
            let running = if p.is_idle() { stamp.saturating_sub(slot.since) } else { 0 };
            slot.ran + running
        };
        (s.processors.iter().map(time).sum::<u64>(), s.threads.len() - s.processors.len())
    });
    Usage {
        threads: idle.1,
        idle: timer::micros(idle.0),
        wake_ups: percpu::all().map(|cpu| cpu.wake_ups.load(Ordering::Relaxed)).sum(),
    }
}
