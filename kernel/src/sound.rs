//! Mixes the sound of all programs and keeps the card supplied.
//!
//! The card plays a ring of memory in circles. A thread writes a little ahead of
//! it, a hundred times per second. When nothing plays, the card stops and the
//! thread sleeps.

use alloc::collections::VecDeque;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU64, Ordering};

use luxe_abi::{Error, SOUND_MUTED};
use luxe_sound::{Frame, RATE, SILENCE, add, gain};

use crate::drivers::{FoundSound, SOUND_RING, SoundCard};
use crate::sched::{self, Priority, Thread};
use crate::streams::WaitList;
use crate::sync::SpinLock;
use crate::{kinfo, timer};

const FRAME: usize = 4;
const RING: usize = SOUND_RING / FRAME;
/// How far to write ahead of the card: 60 ms.
const AHEAD: usize = RATE as usize * 60 / 1000;
const PAUSE: u64 = 10_000;
/// What a program may write before it has to wait: 500 ms.
const LONGEST: usize = RATE as usize / 2;
const MOST_STREAMS: usize = 64;

struct Stream {
    waiting: SpinLock<Waiting>,
    changed: WaitList,
}

struct Waiting {
    frames: VecDeque<Frame>,
    /// Nobody writes any more. What is left still plays.
    is_closed: bool,
}

static STREAMS: SpinLock<Vec<Arc<Stream>>> = SpinLock::new(Vec::new());
static MIXER: SpinLock<Option<Arc<Thread>>> = SpinLock::new(None);
/// From 0 to 100, plus `SOUND_MUTED`.
static VOLUME: AtomicU64 = AtomicU64::new(70);

/// Sound from one program.
pub struct SoundWriter(Arc<Stream>);

/// Starts using a card. Returns a description of it.
pub fn init(found: FoundSound) -> String {
    let FoundSound { kind, card } = found;
    kinfo!("sound: {kind}");
    *MIXER.lock() = Some(sched::spawn(Priority::High, move || mix(card)));
    alloc::format!("{kind}, 48 kHz")
}

pub fn open() -> Result<SoundWriter, Error> {
    if MIXER.lock().is_none() {
        return Err(Error::NotFound);
    }
    let waiting = Waiting { frames: VecDeque::with_capacity(LONGEST), is_closed: false };
    let stream = Arc::new(Stream { waiting: SpinLock::new(waiting), changed: WaitList::new() });
    let mut streams = STREAMS.lock();
    if streams.len() >= MOST_STREAMS {
        return Err(Error::InUse);
    }
    streams.push(stream.clone());
    Ok(SoundWriter(stream))
}

pub fn volume() -> Result<u64, Error> {
    if MIXER.lock().is_none() {
        return Err(Error::NotFound);
    }
    Ok(VOLUME.load(Ordering::Relaxed))
}

pub fn set_volume(value: u64) -> Result<(), Error> {
    if value & !SOUND_MUTED > 100 {
        return Err(Error::BadValue);
    }
    VOLUME.store(value, Ordering::Relaxed);
    Ok(())
}

fn wake_mixer() {
    let mixer = MIXER.lock().clone();
    if let Some(mixer) = mixer {
        sched::wake(&mixer);
    }
}

impl SoundWriter {
    /// Takes all frames, and waits whenever too many are waiting.
    pub fn write(&self, bytes: &[u8]) -> Result<(), Error> {
        let (mut frames, rest) = bytes.as_chunks::<FRAME>();
        if !rest.is_empty() {
            return Err(Error::BadValue);
        }
        while !frames.is_empty() {
            let count = self.0.changed.wait_for(|| {
                let mut waiting = self.0.waiting.lock();
                let count = (LONGEST - waiting.frames.len()).min(frames.len());
                let decode = |&[a, b, c, d]: &[u8; FRAME]| {
                    [i16::from_le_bytes([a, b]), i16::from_le_bytes([c, d])]
                };
                waiting.frames.extend(frames[..count].iter().map(decode));
                (count > 0).then_some(count)
            })?;
            frames = &frames[count..];
            wake_mixer();
        }
        Ok(())
    }
}

impl SoundWriter {
    /// Bytes that nobody has heard yet.
    pub fn waiting(&self) -> u64 {
        (self.0.waiting.lock().frames.len() * FRAME) as u64
    }

    /// Silence at once, for a pause.
    pub fn forget(&self) {
        self.0.waiting.lock().frames.clear();
        self.0.changed.wake_all();
    }
}

impl Drop for SoundWriter {
    fn drop(&mut self) {
        self.0.waiting.lock().is_closed = true;
        wake_mixer();
    }
}

/// Adds the next piece of every program. Returns whether anything plays.
fn next_piece(piece: &mut [Frame]) -> bool {
    let volume = VOLUME.load(Ordering::Relaxed);
    let gain = if volume & SOUND_MUTED != 0 { 0 } else { gain(volume as u8) };
    let streams = STREAMS.lock().clone();
    let mut plays = false;
    for stream in &streams {
        let mut waiting = stream.waiting.lock();
        let count = waiting.frames.len().min(piece.len());
        plays |= count > 0;
        let (first, second) = waiting.frames.as_slices();
        let split = first.len().min(count);
        add(&mut piece[..split], &first[..split], gain);
        add(&mut piece[split..count], &second[..count - split], gain);
        waiting.frames.drain(..count);
        drop(waiting);
        stream.changed.wake_all();
    }
    STREAMS.lock().retain(|stream| {
        let waiting = stream.waiting.lock();
        !waiting.is_closed || !waiting.frames.is_empty()
    });
    plays
}

/// Keeps the ring filled. Runs for good.
fn mix(mut card: alloc::boxed::Box<dyn SoundCard>) {
    let mut piece = alloc::vec![SILENCE; AHEAD];
    let has_sound = || STREAMS.lock().iter().any(|s| !s.waiting.lock().frames.is_empty());
    loop {
        while !has_sound() {
            sched::wait(None);
        }
        // Nothing old must be heard.
        card.ring().copy_from(&[0; SOUND_RING]);
        card.play();
        let mut place = card.position() / FRAME;
        let mut written = place;
        // Goes on until the ring holds only silence up to the card.
        let mut silent_since = timer::now();
        while timer::now() < silent_since + 2 * PAUSE + AHEAD as u64 * 1_000_000 / u64::from(RATE) {
            place = card.position() / FRAME;
            let mut lead = (written + RING - place) % RING;
            if lead > AHEAD + RING / 2 {
                // The card has overtaken, because this thread could not run.
                (written, lead) = (place, 0);
            }
            let count = AHEAD.saturating_sub(lead);
            piece[..count].fill(SILENCE);
            if next_piece(&mut piece[..count]) {
                silent_since = timer::now();
            }
            for (index, frame) in piece[..count].iter().enumerate() {
                let [left, right] = frame.map(|part| u32::from(part as u16));
                card.ring().write((written + index) % RING * FRAME, left | right << 16);
            }
            written = (written + count) % RING;
            sched::wait(Some(timer::now() + PAUSE));
        }
        card.stop();
    }
}
