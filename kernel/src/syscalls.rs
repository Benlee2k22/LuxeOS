//! What programs can ask the kernel to do. See `sdk/abi` for the rules.

use luxe_abi::{self as abi, Error};

use crate::arch::percpu;
use crate::process::{self, Ending, Process};
use crate::{sched, timer};

/// Called by the entry code with interrupts on, on the thread's kernel stack.
pub extern "sysv64" fn handle(number: u64, a: u64, b: u64, c: u64, _d: u64) -> i64 {
    process::end_if_stopped();
    if number == abi::END_THREAD {
        process::end_thread();
    }
    let result = {
        let thread = sched::current();
        match &thread.process {
            Some(process) => perform(process, number, a, b, c),
            None => Err(Error::UnknownCall),
        }
    };
    process::end_if_stopped();
    match result {
        // Results are addresses, times and numbers far below the sign bit.
        Ok(value) => value as i64,
        Err(error) => error as i64,
    }
}

fn perform(
    process: &alloc::sync::Arc<Process>,
    number: u64,
    a: u64,
    b: u64,
    c: u64,
) -> Result<u64, Error> {
    match number {
        abi::EXIT => process.stop(Ending::Finished(a as i32)),
        abi::PRINT => print(process, a, b)?,
        abi::SLEEP => {
            let end = timer::now().saturating_add(a);
            while timer::now() < end && !process.is_stopping() {
                sched::wait(Some(end));
            }
        }
        abi::YIELD => sched::yield_now(),
        abi::TIME => return Ok(timer::now()),
        abi::MAP => return process.map(a),
        abi::UNMAP => process.unmap(a)?,
        abi::PROCESS_ID => return Ok(process.id),
        abi::START_THREAD => return Process::start_thread(process, a, b, c),
        abi::PROCESSORS => return Ok(percpu::count() as u64),
        _ => return Err(Error::UnknownCall),
    }
    Ok(0)
}

fn print(process: &Process, address: u64, length: u64) -> Result<(), Error> {
    let mut bytes = [0; abi::LONGEST_TEXT];
    let bytes = usize::try_from(length)
        .ok()
        .and_then(|length| bytes.get_mut(..length))
        .ok_or(Error::BadValue)?;
    process.read(address, bytes)?;
    process.print(core::str::from_utf8(bytes).map_err(|_| Error::BadValue)?);
    Ok(())
}
