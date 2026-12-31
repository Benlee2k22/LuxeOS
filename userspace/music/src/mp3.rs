use alloc::vec;
use alloc::vec::Vec;

use luxe_sound::{Frame, SILENCE};
use nanomp3::{Decoder, MAX_SAMPLES_PER_FRAME, VbrTag, frames};

/// Pieces depend on what came before them, but not further back than this.
const BEFORE: usize = 10;
/// Decoded frames that stay for a moment.
const KEPT: usize = 8192;

pub struct Mp3 {
    file: Vec<u8>,
    /// Where each piece starts.
    pieces: Vec<usize>,
    /// Frames in each piece.
    size: usize,
    pub rate: u32,
    /// Frames of the song, without what the encoder has added.
    pub length: u64,
    /// Frames at the start that belong to the encoder.
    delay: u64,
    decoder: Decoder,
    /// The next piece to decode.
    next: usize,
    window: Vec<Frame>,
    /// Number of the first frame in the window, counted with the delay.
    first: u64,
    samples: Vec<i16>,
}

impl Mp3 {
    pub fn new(file: Vec<u8>) -> Option<Self> {
        let mut all = frames(&file).peekable();
        let start = all.peek()?;
        let (rate, size) = (start.sample_rate, start.samples);
        let tag = VbrTag::parse(start.data);
        // The tag is a piece without sound.
        let pieces: Vec<usize> = all
            .skip(usize::from(tag.is_some()))
            .filter(|piece| (piece.sample_rate, piece.samples) == (rate, size))
            .map(|piece| piece.offset)
            .collect();
        if rate == 0 || size == 0 {
            return None;
        }
        // Decoding adds 529 frames of its own.
        let added = tag.and_then(|tag| tag.encoder_delay_padding);
        let (delay, padding) = added.map_or((0, 0), |(delay, padding)| {
            (u64::from(delay) + 529, u64::from(padding).saturating_sub(529))
        });
        let length = (pieces.len() as u64 * size as u64).saturating_sub(delay + padding);
        Some(Self {
            file,
            pieces,
            size,
            rate,
            length,
            delay,
            decoder: Decoder::new(),
            next: 0,
            window: Vec::new(),
            first: 0,
            samples: vec![0; MAX_SAMPLES_PER_FRAME],
        })
    }

    /// One frame at the rate of the file. Quick if frames are asked for in order.
    pub fn frame(&mut self, index: u64) -> Frame {
        let place = index.saturating_add(self.delay);
        let end = self.first + self.window.len() as u64;
        let is_near = place >= self.first && place < end + 4 * self.size as u64;
        if !is_near {
            self.jump(place);
        }
        while self.next < self.pieces.len() && place >= self.first + self.window.len() as u64 {
            self.decode();
        }
        let inside = usize::try_from(place - self.first).ok();
        inside.and_then(|at| self.window.get(at)).copied().unwrap_or(SILENCE)
    }

    fn jump(&mut self, place: u64) {
        let piece = usize::try_from(place / self.size as u64).unwrap_or(usize::MAX);
        let piece = piece.min(self.pieces.len());
        self.decoder = Decoder::new();
        self.next = piece.saturating_sub(BEFORE);
        while self.next < piece {
            self.decode();
        }
        self.window.clear();
        self.first = piece as u64 * self.size as u64;
        // Behind the end, nothing is left to decode.
        self.first = self.first.min(place);
    }

    /// Adds the next piece to the window. What is damaged becomes silence.
    fn decode(&mut self) {
        if self.window.len() > KEPT {
            let gone = self.window.len() - KEPT / 2;
            self.window.drain(..gone);
            self.first += gone as u64;
        }
        let start = self.pieces[self.next];
        self.next += 1;
        // The decoder looks at the head of the next piece as well.
        let end = self.pieces.get(self.next + 1).map_or(self.file.len(), |&next| next + 4);
        let bytes = self.file.get(start..end.max(start)).unwrap_or(&[]);
        let length = self.window.len() + self.size;
        if let (_, Ok(info)) = self.decoder.decode(bytes, &mut self.samples) {
            let channels = usize::from(info.channels.num());
            let count = (info.samples_produced * channels).min(self.samples.len());
            let samples = self.samples[..count].chunks_exact(channels);
            self.window.extend(samples.take(self.size).map(|s| [s[0], s[channels - 1]]));
        }
        self.window.resize(length, SILENCE);
    }
}
