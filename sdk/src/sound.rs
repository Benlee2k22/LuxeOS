//! Playing sound.

use alloc::vec::Vec;

use luxe_abi::{self as abi, Error};

use crate::{call, harmless};

/// Frames per second.
pub const RATE: u32 = 48_000;

/// Something that plays. All programs can play at the same time.
pub struct Sound(u64);

impl Sound {
    /// Fails with `Error::NotFound` if there is no sound card.
    pub fn open() -> Result<Self, Error> {
        harmless(abi::OPEN_SOUND, [0; 4]).map(Self)
    }

    /// Plays frames of left and right, after those before. Waits when 500 ms are
    /// ahead.
    pub fn play(&self, frames: &[[i16; 2]]) -> Result<(), Error> {
        // The kernel takes at most 256 KB at once.
        for piece in frames.chunks(16 * 1024) {
            let bytes: Vec<u8> =
                piece.iter().flatten().flat_map(|part| part.to_le_bytes()).collect();
            let values = [self.0, abi::CONTINUE, bytes.as_ptr() as u64, bytes.len() as u64];
            // SAFETY: the kernel only reads these bytes.
            unsafe { call(abi::WRITE, values) }?;
        }
        Ok(())
    }

    /// Frames that nobody has heard yet.
    pub fn waiting(&self) -> u64 {
        let mut bytes = [0; abi::Info::SIZE];
        // SAFETY: the kernel writes exactly this many bytes.
        let result = unsafe { call(abi::INFO, [self.0, bytes.as_mut_ptr() as u64, 0, 0]) };
        result.map_or(0, |_| abi::Info::from_bytes(&bytes).size / 4)
    }

    /// Forgets those frames, so that there is silence at once.
    pub fn forget(&self) {
        let _ = harmless(abi::SET_SIZE, [self.0, 0, 0, 0]);
    }
}

impl Drop for Sound {
    fn drop(&mut self) {
        let _ = harmless(abi::CLOSE, [self.0, 0, 0, 0]);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Volume {
    /// From 0 to 100.
    pub level: u8,
    pub is_muted: bool,
}

impl Volume {
    fn from_number(number: u64) -> Self {
        Self { level: number as u8, is_muted: number & abi::SOUND_MUTED != 0 }
    }
}

/// `None` if there is no sound card.
pub fn volume() -> Option<Volume> {
    harmless(abi::VOLUME, [abi::VOLUME_LOOK, 0, 0, 0]).ok().map(Volume::from_number)
}

/// Only programs of the system may do this.
pub fn set_volume(volume: Volume) -> Result<(), Error> {
    let muted = if volume.is_muted { abi::SOUND_MUTED } else { 0 };
    let number = u64::from(volume.level.min(100)) | muted;
    harmless(abi::VOLUME, [number, 0, 0, 0]).map(|_| ())
}
