//! Lets one program have the whole screen, the mouse and the keyboard.
//!
//! The console steps back meanwhile and returns when the program ends.

use alloc::collections::VecDeque;
use alloc::sync::{Arc, Weak};

use luxe_abi::{Error, InputEvent, Screen};
use luxe_boot_protocol::{FRAMEBUFFER_BASE, PixelFormat};

use crate::arch::paging;
use crate::display::DISPLAY;
use crate::drivers::{graphics, vmmdev};
use crate::process::{Ending, Process};
use crate::streams::WaitList;
use crate::sync::SpinLock;
use crate::{console, memory};

const LONGEST_QUEUE: usize = 512;

struct Owner {
    process: Weak<Process>,
    events: SpinLock<VecDeque<InputEvent>>,
    changed: WaitList,
}

/// Physical address and size of what the program with the screen draws on, and where
/// the kernel sees it.
struct Shown {
    physical: u64,
    bytes: u64,
    /// Virtual address and size, for as long as the physical address stays.
    window: Option<(u64, u64)>,
}

static SHOWN: SpinLock<Shown> = SpinLock::new(Shown { physical: 0, bytes: 0, window: None });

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
    remember(&memory);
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

/// Changes the size of the screen for the program that has it. The memory from
/// before must not be in use any more.
pub fn set_size(process: &Process, (width, height): (u64, u64)) -> Result<ScreenMemory, Error> {
    let size = u16::try_from(width).ok().zip(u16::try_from(height).ok()).ok_or(Error::BadValue)?;
    process.unmap_screen();
    let new = graphics::set(size);
    let mut memory = describe().ok_or(Error::NotFound)?;
    if let Some(new) = new {
        memory.physical = new.physical;
        memory.bytes = u64::from(new.stride) * u64::from(new.height) * 4;
        memory.screen = Screen {
            address: 0,
            width: new.width,
            height: new.height,
            stride: new.stride,
            // These cards know only this order.
            red_first: false,
            scale: if new.height >= 1800 { 2 } else { 1 },
        };
    }
    remember(&memory);
    Ok(memory)
}

fn remember(memory: &ScreenMemory) {
    let mut shown = SHOWN.lock();
    if shown.physical != memory.physical {
        shown.window = None;
    }
    (shown.physical, shown.bytes) = (memory.physical, memory.bytes);
}

/// Makes the screen black. No program may draw.
pub fn darken() {
    let window = if is_taken() {
        let mut shown = SHOWN.lock();
        let bytes = shown.bytes;
        if shown.window.is_none_or(|(_, size)| size < bytes) {
            shown.window = memory::map_device(shown.physical, bytes).map(|start| (start, bytes));
        }
        shown.window.map(|(start, _)| (start, bytes))
    } else {
        let guard = DISPLAY.lock();
        guard.as_ref().map(|display| {
            let bytes = display.arrangement().0 as u64 * display.surface.bounds().height as u64 * 4;
            (FRAMEBUFFER_BASE, bytes)
        })
    };
    let Some((start, bytes)) = window else { return };
    for at in 0..bytes / 8 {
        // SAFETY: this is the memory of the screen, all of which is mapped. Whoever
        // draws on it stands still.
        unsafe { (start as *mut u64).add(at as usize).write_volatile(0) };
    }
}

/// Whoever has the screen draws all of it again.
pub fn light_up() {
    if !send(InputEvent::Woken) {
        console::show_again();
    }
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
        graphics::restore();
        let old = OWNER.lock().take();
        drop(old);
        vmmdev::show_host_pointer(true);
        console::show_again();
    }
}
