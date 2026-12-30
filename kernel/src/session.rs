//! The part of the kernel that talks to the person: live figures, the list of
//! programs and a line for commands. Phase 5 replaces it with a real terminal.

use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;

use luxe_abi::Error;
use luxe_keyboard::{Decoder, Key};

use crate::arch::{percpu, ps2};
use crate::process::{Ending, Process, StartError};
use crate::sched::{self, Thread};
use crate::start_screen::{Detail, Mark, PROGRAM_ROWS, StartScreen};
use crate::sync::SpinLock;
use crate::{Size, files, line, memory, start_program, timer};

const SECOND: u64 = 1_000_000;
/// More than fits on the widest screen.
const LONGEST_INPUT: usize = 400;
/// Programs may print as often as they like. The screen follows at this pace.
const PROGRAM_PACE: u64 = 50_000;

/// The thread that runs `Session::run`.
static THREAD: SpinLock<Option<Arc<Thread>>> = SpinLock::new(None);

/// Tells the session that a key or something about a program has changed.
/// Interrupt handlers may call this.
pub fn notify() {
    if let Some(thread) = &*THREAD.lock() {
        sched::wake(thread);
    }
}

pub struct Session {
    pub screen: StartScreen,
    /// Memory the kernel had before its allocator started.
    pub reserved: u64,
    /// What the allocator began with.
    pub free_at_start: u64,
}

struct Entry {
    process: Arc<Process>,
    shown: Option<(Mark, String)>,
}

impl Session {
    /// Shows everything and takes commands. Never returns.
    pub fn run(mut self) {
        *THREAD.lock() = Some(sched::current());
        let mut keyboard = Decoder::new();
        let mut input = String::new();
        let mut entries: Vec<Entry> = Vec::new();
        self.screen.show_programs();
        self.start(&mut entries, "clock", "");
        self.screen.input(&input, "");

        let mut last = (timer::now(), sched::usage());
        let mut next = last.0;
        let mut next_programs = 0;
        loop {
            let mut changed = false;
            let mut answer = String::new();
            while let Some(byte) = ps2::next_byte() {
                match keyboard.push(byte).and_then(|event| event.key) {
                    Some(Key::Enter) => {
                        #[cfg(feature = "input-test")]
                        crate::kinfo!("input: {input}");
                        answer = self.command(&mut entries, input.trim());
                        input.clear();
                        changed = true;
                    }
                    Some(key) => changed |= edit(&mut input, key),
                    None => {}
                }
            }
            if changed {
                self.screen.input(&input, &answer);
            }

            let now = timer::now();
            if now >= next_programs {
                self.update_programs(&mut entries);
                next_programs = now + PROGRAM_PACE;
            }
            if now >= next {
                last = self.update_figures(&entries, last);
                next = (now / SECOND + 1) * SECOND;
            }
            // Come back soon only if a notice arrived during the pause.
            sched::wait(Some(next));
            if timer::now() < next_programs && !ps2::has_bytes() {
                sched::sleep(next_programs - timer::now().min(next_programs));
            }
        }
    }

    fn start(&mut self, entries: &mut Vec<Entry>, name: &str, arguments: &str) -> String {
        // Make room: first drop old programs that have ended.
        if entries.len() >= PROGRAM_ROWS {
            match entries.iter().position(|entry| entry.process.ending().is_some()) {
                Some(index) => _ = entries.remove(index),
                None => return "The list is full. Stop a program first.".into(),
            }
            entries.iter_mut().for_each(|entry| entry.shown = None);
        }
        match start_program(name, arguments) {
            Ok(process) => {
                entries.push(Entry { process, shown: None });
                String::new()
            }
            Err(StartError::File(Error::NotFound)) => {
                format!("There is no program called \"{name}\".")
            }
            Err(StartError::File(e)) => format!("Could not read {name}: {e}."),
            Err(e) => format!("Could not start {name} ({e:?})."),
        }
    }

    /// Carries out a command and returns what to say about it.
    fn command(&mut self, entries: &mut Vec<Entry>, text: &str) -> String {
        let (name, arguments) = text.split_once(' ').unwrap_or((text, ""));
        match (name, arguments.trim()) {
            ("", _) => String::new(),
            ("stop", name) if !name.is_empty() => {
                let running = |e: &&Entry| e.process.name == name && e.process.ending().is_none();
                match entries.iter().rev().find(running) {
                    Some(entry) => {
                        entry.process.stop(Ending::Stopped);
                        String::new()
                    }
                    None => format!("\"{name}\" is not running."),
                }
            }
            ("threads", "") => {
                sched::log_threads();
                "The list of threads is in the kernel log.".into()
            }
            (name, arguments) => self.start(entries, name, arguments),
        }
    }

    fn update_programs(&mut self, entries: &mut [Entry]) {
        for (row, entry) in entries.iter_mut().enumerate() {
            let output = entry.process.output();
            let state = match entry.process.ending() {
                None => (Mark::Active, output),
                Some(Ending::Finished(0)) if output.is_empty() => (Mark::Quiet, "Done".into()),
                Some(Ending::Finished(0)) => (Mark::Quiet, output),
                Some(Ending::Finished(code)) => {
                    (Mark::Failed, if output.is_empty() { format!("Error {code}") } else { output })
                }
                Some(Ending::Stopped) => (Mark::Quiet, "Stopped".into()),
                Some(Ending::Fault(reason)) => (Mark::Failed, format!("Crashed: {reason}")),
            };
            if entry.shown.as_ref() != Some(&state) {
                self.screen.program(row, state.0, &entry.process.name, &state.1);
                entry.shown = Some(state);
            }
        }
    }

    fn update_figures(
        &mut self,
        entries: &[Entry],
        last: (u64, sched::Usage),
    ) -> (u64, sched::Usage) {
        let now = timer::now();
        let usage = sched::usage();
        let memory = self.reserved + self.free_at_start.saturating_sub(memory::usage().free);
        self.screen.update(Detail::MemoryUse, &Size::exact(memory));

        let passed = (now - last.0) * percpu::count() as u64;
        if passed > SECOND / 2 {
            let idle = (usage.idle - last.1.idle).min(passed);
            let busy = (passed - idle) * 1000 / passed;
            self.screen.update(Detail::ProcessorUse, &line!("{}.{}%", busy / 10, busy % 10));
            #[cfg(feature = "input-test")]
            crate::kinfo!(
                "idle: {passed} us passed, {idle} us asleep, {} wake-ups",
                usage.wake_ups - last.1.wake_ups
            );
        }
        let running = entries.iter().filter(|e| e.process.ending().is_none()).count();
        self.screen.update(
            Detail::Running,
            &line!("{running} program{}, {} threads", plural(running), usage.threads),
        );
        if let Some(space) = files::space() {
            let text = line!("{} of {} free", Size(space.free), Size(space.total));
            self.screen.update(Detail::Files, &text);
        }
        let seconds = now / SECOND;
        let (hours, minutes) = (seconds / 3600, seconds / 60 % 60);
        self.screen.update(Detail::Uptime, &line!("{hours}:{minutes:02}:{:02}", seconds % 60));
        (now, usage)
    }
}

fn plural(count: usize) -> &'static str {
    if count == 1 { "" } else { "s" }
}

/// Applies a key to the line. Returns whether it changed.
fn edit(input: &mut String, key: Key) -> bool {
    match key {
        Key::Character(c) if input.len() + c.len_utf8() <= LONGEST_INPUT => input.push(c),
        Key::Backspace => return input.pop().is_some(),
        _ => return false,
    }
    true
}
