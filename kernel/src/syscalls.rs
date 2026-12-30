//! What programs can ask the kernel to do. See `sdk/abi` for the rules.

use alloc::string::String;

use luxe_abi::{self as abi, Error};

use crate::arch::percpu;
use crate::files::{self, File, Opened};
use crate::process::{self, Ending, Handle, Process};
use crate::{sched, timer};

/// Most bytes that one call moves to or from a file.
const LARGEST_PIECE: u64 = 256 * 1024;

/// Called by the entry code with interrupts on, on the thread's kernel stack.
pub extern "sysv64" fn handle(number: u64, a: u64, b: u64, c: u64, d: u64) -> i64 {
    process::end_if_stopped();
    if number == abi::END_THREAD {
        process::end_thread();
    }
    let result = {
        let thread = sched::current();
        match &thread.process {
            Some(process) => perform(process, number, [a, b, c, d]),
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
    [a, b, c, d]: [u64; 4],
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
        abi::ARGUMENTS => {
            if b < abi::LONGEST_ARGUMENTS as u64 {
                return Err(Error::BadValue);
            }
            process.write(a, process.arguments.as_bytes())?;
            return Ok(process.arguments.len() as u64);
        }
        abi::OPEN => return open(process, a, b, c),
        abi::CLOSE => {
            if let Opened::File(file) = &process.remove_handle(a)?.item {
                file.flush()?;
            }
        }
        abi::READ => {
            let handle = process.handle(a)?;
            let mut data = files::buffer(d.min(LARGEST_PIECE) as usize)?;
            let length = file(&handle)?.read(b, &mut data)?;
            process.write(c, &data[..length])?;
            return Ok(length as u64);
        }
        abi::WRITE => {
            let handle = process.handle(a)?;
            let file = changeable_file(&handle)?;
            let mut data = files::buffer(d.min(LARGEST_PIECE) as usize)?;
            process.read(c, &mut data)?;
            file.write(b, &data)?;
            return Ok(data.len() as u64);
        }
        abi::INFO => {
            let info = match &process.handle(a)?.item {
                Opened::File(file) => file.info()?,
                Opened::Folder(_) => abi::Info { size: 0, modified: 0, folder: true },
            };
            process.write(b, &info.to_bytes())?;
        }
        abi::SET_SIZE => {
            let handle = process.handle(a)?;
            changeable_file(&handle)?.set_size(b)?;
        }
        abi::LIST => return list(process, a, b, c, d),
        abi::CREATE_FOLDER => files::create_folder(&path(process, a, b)?)?,
        abi::REMOVE => files::remove(&path(process, a, b)?)?,
        abi::RENAME => files::rename(&path(process, a, b)?, &path(process, c, d)?)?,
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

/// Copies a path from a program.
fn path(process: &Process, address: u64, length: u64) -> Result<String, Error> {
    if length > abi::LONGEST_PATH as u64 {
        return Err(Error::BadName);
    }
    let mut bytes = files::buffer(length as usize)?;
    process.read(address, &mut bytes)?;
    String::from_utf8(bytes).map_err(|_| Error::BadName)
}

fn open(process: &Process, address: u64, length: u64, options: u64) -> Result<u64, Error> {
    let writable = options & abi::OPEN_WRITE != 0;
    let create = options & abi::OPEN_CREATE != 0;
    if options & !(abi::OPEN_WRITE | abi::OPEN_CREATE) != 0 || create && !writable {
        return Err(Error::BadValue);
    }
    let item = files::open(&path(process, address, length)?, create)?;
    process.add_handle(Handle { item, writable })
}

fn file(handle: &Handle) -> Result<&File, Error> {
    match &handle.item {
        Opened::File(file) => Ok(file),
        Opened::Folder(_) => Err(Error::WrongKind),
    }
}

fn changeable_file(handle: &Handle) -> Result<&File, Error> {
    let file = file(handle)?;
    if handle.writable { Ok(file) } else { Err(Error::ReadOnly) }
}

fn list(
    process: &Process,
    handle: u64,
    index: u64,
    address: u64,
    length: u64,
) -> Result<u64, Error> {
    if length < abi::LONGEST_ITEM as u64 {
        return Err(Error::BadValue);
    }
    let handle = process.handle(handle)?;
    let Opened::Folder(items) = &handle.item else { return Err(Error::WrongKind) };
    let item = usize::try_from(index).ok().and_then(|index| items.get(index));
    let Some((name, info)) = item else { return Ok(0) };
    process.write(address, &info.to_bytes())?;
    process.write(address + abi::Info::SIZE as u64, name.as_bytes())?;
    Ok((abi::Info::SIZE + name.len()) as u64)
}
