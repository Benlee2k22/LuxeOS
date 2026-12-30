//! What the kernel does after start-up, until there are programs to run: show
//! live figures once a second and take keyboard input.

use alloc::string::String;

use luxe_keyboard::{Decoder, Key};

use crate::arch::ps2;
use crate::start_screen::{Detail, StartScreen};
use crate::{Size, line, memory, timer};

const SECOND: u64 = 1_000_000;
/// More than fits on the widest screen.
const LONGEST_INPUT: usize = 400;

/// `reserved` is the memory the kernel had before its allocator started, and
/// `free_at_start` what the allocator began with.
pub fn run(mut screen: StartScreen, reserved: u64, free_at_start: u64) -> ! {
    let mut keyboard = Decoder::new();
    let mut input = String::new();
    screen.input(&input);

    let mut last = timer::idle_time();
    let mut next = timer::now();
    loop {
        let mut changed = false;
        while let Some(byte) = ps2::next_byte() {
            if let Some(key) = keyboard.push(byte).and_then(|event| event.key) {
                changed |= edit(&mut input, key);
            }
        }
        if changed {
            screen.input(&input);
        }

        if timer::now() >= next {
            let idle = timer::idle_time();
            let used = reserved + free_at_start.saturating_sub(memory::usage().free);
            screen.update(Detail::MemoryUse, &Size::exact(used));
            let passed = (idle.at - last.at).max(1);
            let asleep = (idle.asleep - last.asleep).min(passed);
            // The first moment covers start-up, not normal use.
            if last.wake_ups > 0 {
                let busy = (passed - asleep) * 1000 / passed;
                screen.update(Detail::ProcessorUse, &line!("{}.{}%", busy / 10, busy % 10));
            }
            #[cfg(feature = "input-test")]
            crate::kinfo!(
                "idle: {passed} us passed, {asleep} us asleep, {} wake-ups",
                idle.wake_ups - last.wake_ups
            );
            last = idle;
            let seconds = idle.at / SECOND;
            let (hours, minutes) = (seconds / 3600, seconds / 60 % 60);
            screen.update(Detail::Uptime, &line!("{hours}:{minutes:02}:{:02}", seconds % 60));
            next = (seconds + 1) * SECOND;
        }
        timer::sleep_until(next, ps2::has_bytes);
    }
}

/// Applies a key to the line. Returns whether it changed.
fn edit(input: &mut String, key: Key) -> bool {
    match key {
        Key::Character(c) if input.len() + c.len_utf8() <= LONGEST_INPUT => input.push(c),
        Key::Backspace => return input.pop().is_some(),
        Key::Enter => {
            #[cfg(feature = "input-test")]
            crate::kinfo!("input: {input}");
            input.clear();
        }
        _ => return false,
    }
    true
}
