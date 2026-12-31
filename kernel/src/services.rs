//! Programs that run in the background from the start.

use alloc::string::String;

use crate::process::{Ending, Handle, Item};
use crate::sched::{self, Priority};
use crate::sync::SpinLock;
use crate::{kinfo, kwarn, power, timer};

/// Starts a program and starts it again when it fails.
///
/// `needed`: the computer cannot do without it, so it starts again whatever happens.
/// Otherwise, it may end when it has nothing to do, and has only a few tries.
pub fn keep_running(name: &'static str, needed: bool) {
    const TRIES: u32 = 3;
    sched::spawn(Priority::Normal, move || {
        // After failures, wait longer and longer.
        let mut pause = 1_000_000;
        let mut failures = 0;
        loop {
            let started = timer::now();
            let output = Handle::new(Item::Text(SpinLock::new(String::new())), true);
            let streams = [output.clone(), output.clone(), output.clone()];
            match crate::start_background(name, streams) {
                Ok(process) => {
                    let ending = process.wait();
                    if power::is_stopping() {
                        return;
                    }
                    let text = match &output.item {
                        Item::Text(text) => text.lock().clone(),
                        _ => String::new(),
                    };
                    if !needed && matches!(ending, Ok(Ending::Finished(0))) {
                        kinfo!("{name}: {}", text.trim());
                        return;
                    }
                    kwarn!("{name} has ended: {ending:?}, it said: {}", text.trim());
                }
                Err(e) => kwarn!("{name} did not start: {e:?}"),
            }
            failures += 1;
            if !needed && failures >= TRIES {
                return;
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
