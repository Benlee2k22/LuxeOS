//! Hands the network card to one program, which does everything else.
//!
//! The kernel knows frames, but nothing about addresses or connections. If the
//! program that does ends or crashes, the kernel starts it again.

use alloc::boxed::Box;
use alloc::string::String;

use luxe_abi::{CardState, Error, LONGEST_FRAME};

use crate::drivers::{self, FoundCard, NetworkCard};
use crate::process::{Handle, Item};
use crate::sched::{self, Priority};
use crate::streams::WaitList;
use crate::sync::SpinLock;
use crate::{kinfo, kwarn, power, timer};

/// The program that owns the card.
pub const SERVICE: &str = "networking";

struct Card {
    device: Box<dyn NetworkCard>,
    is_taken: bool,
    /// When a frame came or went for the last time.
    last_use: u64,
    received: u64,
    sent: u64,
}

static CARD: SpinLock<Option<Card>> = SpinLock::new(None);
/// Wakes the owner when a frame has arrived.
static CHANGED: WaitList = WaitList::new();

/// The right to use the card.
pub struct NetworkOwner(());

/// Starts using a card. Returns a description of it.
pub fn init(found: FoundCard) -> String {
    let FoundCard { kind, card: device, interrupt } = found;
    let [a, b, c, d, e, f] = device.address();
    let address = alloc::format!("{a:02x}:{b:02x}:{c:02x}:{d:02x}:{e:02x}:{f:02x}");
    let how = if interrupt.is_some() { "sends interrupts" } else { "has to be asked" };
    kinfo!("network: {kind} card, {address}, {how}");
    let card = Card { device, is_taken: false, last_use: 0, received: 0, sent: 0 };
    *CARD.lock() = Some(card);
    let watcher = sched::spawn(Priority::High, move || watch(interrupt.is_some()));
    if let Some(index) = interrupt {
        drivers::wake_on_interrupt(index, watcher);
    }
    alloc::format!("{kind} card, {address}")
}

/// Wakes the owner of the card whenever a frame waits. Runs for good.
fn watch(has_interrupts: bool) {
    loop {
        let (is_waiting, idle) = match &*CARD.lock() {
            Some(card) if card.is_taken => {
                (card.device.has_frame(), timer::now().saturating_sub(card.last_use))
            }
            _ => (false, u64::MAX),
        };
        if is_waiting {
            CHANGED.wake_all();
        }
        // A card without interrupts is asked more often while it is busy.
        let pause = match idle {
            _ if has_interrupts => 1_000_000,
            0..200_000 => 300,
            200_000..5_000_000 => 2_000,
            u64::MAX => 100_000,
            _ => 10_000,
        };
        sched::wait(Some(timer::now() + pause));
    }
}

/// Gives the card to a program, if there is one and nobody has it.
pub fn take() -> Result<NetworkOwner, Error> {
    let mut card = CARD.lock();
    let card = card.as_mut().ok_or(Error::NotFound)?;
    if card.is_taken {
        return Err(Error::InUse);
    }
    card.is_taken = true;
    Ok(NetworkOwner(()))
}

/// Uses the card while no other processor does.
fn with_card<T>(action: impl FnOnce(&mut Card) -> Result<T, Error>) -> Result<T, Error> {
    CARD.lock().as_mut().map_or(Err(Error::NotFound), action)
}

impl NetworkOwner {
    pub fn state(&self) -> Result<CardState, Error> {
        with_card(|card| {
            Ok(CardState {
                address: card.device.address(),
                connected: card.device.is_connected(),
                received: card.received,
                sent: card.sent,
            })
        })
    }

    /// Copies the next frame and returns its length.
    pub fn receive(&self, into: &mut [u8; LONGEST_FRAME]) -> Result<usize, Error> {
        with_card(|card| {
            let length = card.device.receive(into).ok_or(Error::NotReady)?;
            card.last_use = timer::now();
            card.received += length as u64;
            Ok(length)
        })
    }

    pub fn send(&self, frame: &[u8]) -> Result<(), Error> {
        if !(14..=LONGEST_FRAME).contains(&frame.len()) {
            return Err(Error::BadValue);
        }
        with_card(|card| {
            if !card.device.send(frame) {
                return Err(Error::NotReady);
            }
            card.last_use = timer::now();
            card.sent += frame.len() as u64;
            Ok(())
        })
    }

    pub fn is_ready(&self) -> bool {
        CARD.lock().as_ref().is_some_and(|card| card.device.has_frame())
    }

    pub fn changed(&self) -> &WaitList {
        &CHANGED
    }
}

impl Drop for NetworkOwner {
    fn drop(&mut self) {
        if let Some(card) = &mut *CARD.lock() {
            card.is_taken = false;
        }
    }
}

/// Bytes that were received and sent since the start.
pub fn transferred() -> (u64, u64) {
    CARD.lock().as_ref().map_or((0, 0), |card| (card.received, card.sent))
}

/// Starts the program for the network, if there is a card, and starts it again
/// whenever it ends.
pub fn start_service() {
    if CARD.lock().is_none() {
        return;
    }
    sched::spawn(Priority::Normal, || {
        // After failures, wait longer and longer.
        let mut pause = 1_000_000;
        loop {
            let started = timer::now();
            let output = Handle::new(Item::Text(SpinLock::new(String::new())), true);
            let streams = [output.clone(), output.clone(), output.clone()];
            match crate::start_background(SERVICE, streams) {
                Ok(process) => {
                    let ending = process.wait();
                    if power::is_stopping() {
                        return;
                    }
                    kwarn!("the program for the network has ended: {ending:?}");
                    if let Item::Text(text) = &output.item {
                        let text = text.lock().clone();
                        kwarn!("it said: {}", text.trim());
                    }
                }
                Err(e) => kwarn!("the program for the network did not start: {e:?}"),
            }
            let has_worked = timer::now() - started > 60_000_000;
            pause = if has_worked { 1_000_000 } else { (pause * 2).min(60_000_000) };
            sched::sleep(pause);
            if power::is_stopping() {
                return;
            }
        }
    });
}
