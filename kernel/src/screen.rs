//! Lets one program have the whole screen, the mouse and the keyboard.
//!
//! The console steps back meanwhile and returns when the program ends.

use alloc::collections::VecDeque;
use alloc::sync::{Arc, Weak};

use luxe_abi::{Error, InputEvent, Screen};
use luxe_boot_protocol::{FRAMEBUFFER_BASE, PixelFormat};

use crate::arch::paging;
use crate::console;
use crate::display::DISPLAY;
use crate::drivers::vmmdev;
use crate::process::{Ending, Process};
use crate::streams::WaitList;
use crate::sync::SpinLock;

const LONGEST_QUEUE: usize = 512;

struct Owner {
    process: Weak<Process>,
    events: SpinLock<VecDeque<InputEvent>>,
    changed: WaitList,
}

static OWNER: SpinLock<Option<Arc<Owner>>> = SpinLock::new(None);

/// The right to use the screen.
pub struct ScreenOwner(Arc<Owner>);

/// Physical address and size of the screen memory, and how it is arranged. The
/// address in the result is still missing.
pub struct ScreenMemory {
    pub physical: u64,
    pub bytes: u64,
    pub screen: Screen,
}

fn owner() -> Option<Arc<Owner>> {
    OWNER.lock().clone()
}

pub fn is_taken() -> bool {
    OWNER.lock().is_some()
}

/// Gives the screen to a program, if there is one and nobody has it.
pub fn take(process: &Arc<Process>) -> Result<(ScreenOwner, ScreenMemory), Error> {
    let memory = describe().ok_or(Error::NotFound)?;
    let new = Arc::new(Owner {
        process: Arc::downgrade(process),
        events: SpinLock::new(VecDeque::new()),
        changed: WaitList::new(),
    });
    {
        let mut owner = OWNER.lock();
        if owner.is_some() {
            return Err(Error::InUse);
        }
        *owner = Some(new.clone());
    }
    vmmdev::show_host_pointer(false);
    // Whoever draws right now has the lock. Afterwards nobody else does.
    drop(DISPLAY.lock());
    Ok((ScreenOwner(new), memory))
}

fn describe() -> Option<ScreenMemory> {
    let guard = DISPLAY.lock();
    let display = guard.as_ref()?;
    let bounds = display.surface.bounds();
    let (stride, format) = display.arrangement();
    drop(guard);
    // SAFETY: the bootloader mapped the screen for good, and this only reads
    // the tables.
    let physical = unsafe { paging::translate(paging::kernel_root(), FRAMEBUFFER_BASE)? };
    let screen = Screen {
        address: 0,
        width: bounds.width as u32,
        height: bounds.height as u32,
        stride: stride as u32,
        red_first: format == PixelFormat::RGBX,
        scale: if bounds.height >= 1800 { 2 } else { 1 },
    };
    Some(ScreenMemory { physical, bytes: stride as u64 * bounds.height as u64 * 4, screen })
}

/// Hands an event to the program with the screen. Returns whether there is one.
pub fn send(event: InputEvent) -> bool {
    let Some(owner) = owner() else { return false };
    {
        let mut events = owner.events.lock();
        // Movements that nobody has seen yet become one.
        let is_full = events.len() >= LONGEST_QUEUE;
        match (events.back_mut(), event) {
            (Some(InputEvent::Motion { x, y }), InputEvent::Motion { x: more_x, y: more_y }) => {
                *x += more_x;
                *y += more_y;
            }
            (Some(last @ InputEvent::Position { .. }), InputEvent::Position { .. }) => {
                *last = event;
            }
            _ if !is_full => events.push_back(event),
            _ => {}
        }
    }
    owner.changed.wake_all();
    true
}

/// Ends the program with the screen, for when it does not react any more.
pub fn take_back() {
    if let Some(process) = owner().and_then(|owner| owner.process.upgrade()) {
        process.stop(Ending::Stopped);
    }
}

impl ScreenOwner {
    pub fn next_event(&self) -> Result<InputEvent, Error> {
        self.0.events.lock().pop_front().ok_or(Error::NotReady)
    }

    pub fn is_ready(&self) -> bool {
        !self.0.events.lock().is_empty()
    }

    pub fn changed(&self) -> &WaitList {
        &self.0.changed
    }
}

impl Drop for ScreenOwner {
    fn drop(&mut self) {
        // First of all, so that two never draw at the same time.
        if let Some(process) = self.0.process.upgrade() {
            process.unmap_screen();
        }
        let old = OWNER.lock().take();
        drop(old);
        vmmdev::show_host_pointer(true);
        console::show_again();
    }
}
