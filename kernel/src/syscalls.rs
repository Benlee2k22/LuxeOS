//! What programs can ask the kernel to do. See `sdk/abi` for the rules.

use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::Ordering;

use luxe_abi::{self as abi, Error, Info, Kind};

use crate::arch::{cpu, percpu};
use crate::channels::{self, Message};
use crate::drivers::graphics;
use crate::files::{self, File, Opened};
use crate::firmware::FirmwareOwner;
use crate::memory::SharedMemory;
use crate::process::{self, Ending, Handle, Item, Launch, Process, StartError};
use crate::rights::Owner;
use crate::{console, firmware, network, power, reports, sched, screen, sound, streams, timer};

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

fn perform(process: &Arc<Process>, number: u64, [a, b, c, d]: [u64; 4]) -> Result<u64, Error> {
    let owner = &process.owner;
    match number {
        abi::EXIT => process.stop(Ending::Finished(a as i32)),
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
            if let Item::File(file) = &process.remove_handle(a)?.item {
                file.flush()?;
            }
        }
        abi::READ => {
            let handle = process.handle(a)?;
            let mut data = files::buffer(d.min(LARGEST_PIECE) as usize)?;
            let length = read(&handle, b, &mut data)?;
            process.write(c, &data[..length])?;
            return Ok(length as u64);
        }
        abi::WRITE => {
            let handle = process.handle(a)?;
            let mut data = files::buffer(d.min(LARGEST_PIECE) as usize)?;
            process.read(c, &mut data)?;
            write(process, &handle, b, &data)?;
            return Ok(data.len() as u64);
        }
        abi::INFO => {
            let mut info = Info { size: 0, modified: 0, kind: Kind::Pipe };
            match &process.handle(a)?.item {
                Item::File(file) => info = file.info()?,
                Item::Folder(_) => info.kind = Kind::Folder,
                Item::Console => info.kind = Kind::Console,
                Item::Reader(_) | Item::Writer(_) | Item::Text(_) => {}
                Item::Sound(sound) => info.size = sound.waiting(),
                Item::Process(_) => info.kind = Kind::Program,
                Item::Shared(shared) => {
                    info = Info { size: shared.size(), modified: 0, kind: Kind::Memory };
                }
                Item::Listener(_)
                | Item::Channel(_)
                | Item::Screen(_)
                | Item::Network(_)
                | Item::Firmware(_) => {
                    info.kind = Kind::Channel;
                }
            }
            process.write(b, &info.to_bytes())?;
        }
        abi::SET_SIZE => {
            let handle = process.handle(a)?;
            match &handle.item {
                Item::Sound(sound) if b == 0 => sound.forget(),
                _ => changeable_file(&handle)?.set_size(b)?,
            }
        }
        abi::LIST => return list(process, a, b, c, d),
        abi::CREATE_FOLDER => files::create_folder(&changeable(process, a, b)?)?,
        abi::REMOVE => files::remove(&changeable(process, a, b)?)?,
        abi::RENAME => files::rename(&changeable(process, a, b)?, &changeable(process, c, d)?)?,
        abi::REPORT => {
            owner.may_see(a)?;
            let text = reports::get(a)?;
            let shown = text.len().min(usize::try_from(c).unwrap_or(usize::MAX));
            process.write(b, &text.as_bytes()[..shown])?;
            return Ok(text.len() as u64);
        }
        abi::PIPE => {
            let (reader, writer) = streams::pipe();
            let reader = process.add_handle(Handle::new(Item::Reader(reader), false))?;
            let writer = process.add_handle(Handle::new(Item::Writer(writer), true))?;
            process.write(a, [reader, writer].map(u64::to_le_bytes).as_flattened())?;
        }
        abi::START => {
            owner.may_manage()?;
            return start(process, a);
        }
        abi::WAIT => return wait(process, a, b, c),
        abi::STOP => {
            owner.may_manage()?;
            let programs = process::all();
            let program = programs.iter().find(|p| p.id == a).ok_or(Error::NotFound)?;
            program.stop(Ending::Stopped);
        }
        abi::FOLDER => {
            let folder = process.folder();
            if (folder.len() as u64) > b {
                return Err(Error::BadValue);
            }
            process.write(a, folder.as_bytes())?;
            return Ok(folder.len() as u64);
        }
        abi::SET_FOLDER => {
            let path = path(process, a, b)?;
            owner.may_read(&path)?;
            match files::open(&path, false)? {
                Opened::Folder(_) => process.set_folder(path),
                Opened::File(_) => return Err(Error::WrongKind),
            }
        }
        abi::CONSOLE => {
            match a {
                abi::CONSOLE_SIZE => {}
                abi::CONSOLE_LINES => console::set_raw(false),
                abi::CONSOLE_KEYS => console::set_raw(true),
                _ => return Err(Error::BadValue),
            }
            let (columns, rows) = console::size();
            return Ok((columns << 16 | rows) as u64);
        }
        abi::POWER => {
            owner.may_manage()?;
            match a {
                abi::POWER_OFF => power::stop_computer(false, process.id),
                abi::POWER_RESTART => power::stop_computer(true, process.id),
                abi::POWER_SLEEP => power::sleep()?,
                _ => return Err(Error::BadValue),
            }
        }
        abi::DATE => return Ok(files::seconds_now()),
        abi::SHARE => {
            if a == 0 || a > abi::LARGEST_SHARED {
                return Err(Error::BadValue);
            }
            let shared = Arc::new(SharedMemory::new(a).ok_or(Error::OutOfMemory)?);
            return process.add_handle(Handle::new(Item::Shared(shared), true));
        }
        abi::MAP_SHARED => return process.map_shared(shared_memory(process, a)?),
        abi::SERVE => {
            owner.may_manage()?;
            let listener = channels::serve(text(process, a, b, abi::LONGEST_SERVICE)?)?;
            return process.add_handle(Handle::new(Item::Listener(listener), false));
        }
        abi::CONNECT => {
            let name = text(process, a, b, abi::LONGEST_SERVICE)?;
            owner.may_connect(&name)?;
            let channel = channels::connect(&name)?;
            return process.add_handle(Handle::new(Item::Channel(channel), true));
        }
        abi::ACCEPT => {
            let handle = process.handle(a)?;
            let Item::Listener(listener) = &handle.item else { return Err(Error::WrongKind) };
            let channel = listener.accept()?;
            return process.add_handle(Handle::new(Item::Channel(channel), true));
        }
        abi::SEND => {
            let handle = process.handle(a)?;
            if let Item::Network(card) = &handle.item {
                if c > abi::LONGEST_FRAME as u64 {
                    return Err(Error::BadValue);
                }
                let mut frame = files::buffer(c as usize)?;
                process.read(b, &mut frame)?;
                card.send(&frame)?;
                return Ok(0);
            }
            let Item::Channel(channel) = &handle.item else { return Err(Error::WrongKind) };
            if c > abi::LONGEST_MESSAGE as u64 {
                return Err(Error::BadValue);
            }
            let mut bytes = files::buffer(c as usize)?;
            process.read(b, &mut bytes)?;
            let shared = if d == abi::NO_HANDLE { None } else { Some(shared_memory(process, d)?) };
            channel.send(Message { bytes, shared })?;
        }
        abi::RECEIVE => return receive(process, a, b, c, d),
        abi::WAIT_ANY => return wait_any(process, a, b, c),
        abi::TAKE_SCREEN => {
            owner.may_manage()?;
            let (owner, mut memory) = screen::take(process)?;
            memory.screen.address = process.map_screen(&memory)?;
            process.write(a, &memory.screen.to_bytes())?;
            return process.add_handle(Handle::new(Item::Screen(owner), false));
        }
        abi::SCREEN_SIZE => {
            let index = usize::try_from(a).map_err(|_| Error::NotFound)?;
            let (width, height) = graphics::size(index).ok_or(Error::NotFound)?;
            return Ok(u64::from(width) << 16 | u64::from(height));
        }
        abi::SET_SCREEN => {
            let handle = process.handle(a)?;
            let Item::Screen(_) = &handle.item else { return Err(Error::WrongKind) };
            let mut memory = screen::set_size(process, (b, c))?;
            memory.screen.address = process.map_screen(&memory)?;
            process.write(d, &memory.screen.to_bytes())?;
        }
        abi::TAKE_NETWORK => {
            owner.may_manage()?;
            let owner = network::take()?;
            return process.add_handle(Handle::new(Item::Network(owner), true));
        }
        abi::NETWORK_STATE => {
            let handle = process.handle(a)?;
            let Item::Network(card) = &handle.item else { return Err(Error::WrongKind) };
            process.write(b, &card.state()?.to_bytes())?;
        }
        abi::TAKE_FIRMWARE => {
            owner.may_manage()?;
            let owner = firmware::take()?;
            return process.add_handle(Handle::new(Item::Firmware(owner), true));
        }
        abi::FIRMWARE => {
            let handle = process.handle(a)?;
            let Item::Firmware(owner) = &handle.item else { return Err(Error::WrongKind) };
            return use_firmware(process, owner, b, c, d);
        }
        abi::RANDOM => {
            if b > abi::MOST_RANDOM as u64 {
                return Err(Error::BadValue);
            }
            let mut bytes = [0; abi::MOST_RANDOM];
            let bytes = &mut bytes[..b as usize];
            for piece in bytes.chunks_mut(8) {
                let value = cpu::random().ok_or(Error::NotFound)?;
                piece.copy_from_slice(&value.to_ne_bytes()[..piece.len()]);
            }
            process.write(a, bytes)?;
        }
        abi::SET_DATE => {
            owner.may_manage()?;
            files::set_clock(a)?;
        }
        abi::NUMBER => {
            let handle = process.handle(a)?;
            let Item::Process(program) = &handle.item else { return Err(Error::WrongKind) };
            return Ok(program.id);
        }
        abi::OPEN_SOUND => {
            return process.add_handle(Handle::new(Item::Sound(sound::open()?), true));
        }
        abi::VOLUME => {
            if a != abi::VOLUME_LOOK {
                owner.may_manage()?;
                sound::set_volume(a)?;
            }
            return sound::volume();
        }
        abi::COPIES => {
            match a {
                abi::COPIES_LOOK => {}
                abi::COPIES_KEEP => owner.may_manage()?,
                _ => owner.may_choose_system()?,
            }
            return files::copies(a);
        }
        _ => return Err(Error::UnknownCall),
    }
    Ok(0)
}

fn use_firmware(
    process: &Process,
    firmware: &FirmwareOwner,
    what: u64,
    place: u64,
    value: u64,
) -> Result<u64, Error> {
    const LARGEST: u64 = 4096;
    let (what, size) = (what & 0xff, what >> 8);
    let port = || u16::try_from(place).map_err(|_| Error::BadValue);
    if size > LARGEST {
        return Err(Error::BadValue);
    }
    let mut buffer = [0; LARGEST as usize];
    let buffer = &mut buffer[..size as usize];
    match what {
        abi::FIRMWARE_ROOT => return Ok(firmware.root()),
        abi::FIRMWARE_READ => {
            firmware.read_memory(place, buffer)?;
            process.write(value, buffer)?;
        }
        abi::FIRMWARE_WRITE => {
            process.read(value, buffer)?;
            firmware.write_memory(place, buffer)?;
        }
        abi::FIRMWARE_PORT_READ => return firmware.read_port(port()?, size).map(u64::from),
        abi::FIRMWARE_PORT_WRITE => firmware.write_port(port()?, size, value as u32)?,
        abi::FIRMWARE_PCI_READ => return Ok(firmware.read_pci(place).into()),
        abi::FIRMWARE_REPORT => {
            firmware.report(text(process, value, size, LARGEST as usize)?);
        }
        _ => return Err(Error::BadValue),
    }
    Ok(0)
}

/// Copies text from a program.
fn text(process: &Process, address: u64, length: u64, limit: usize) -> Result<String, Error> {
    if length > limit as u64 {
        return Err(Error::BadValue);
    }
    let mut bytes = files::buffer(length as usize)?;
    process.read(address, &mut bytes)?;
    String::from_utf8(bytes).map_err(|_| Error::BadValue)
}

/// Copies a path from a program and completes it with the current folder.
fn path(process: &Process, address: u64, length: u64) -> Result<String, Error> {
    let path = text(process, address, length, abi::LONGEST_PATH).map_err(|e| match e {
        Error::BadValue => Error::BadName,
        other => other,
    })?;
    let path = if path.starts_with('/') { path } else { format!("{}/{path}", process.folder()) };
    let path = files::normalize(&path);
    if path.len() > abi::LONGEST_PATH { Err(Error::BadName) } else { Ok(path) }
}

/// The same for something that is about to change, if the program may do that.
fn changeable(process: &Process, address: u64, length: u64) -> Result<String, Error> {
    let path = path(process, address, length)?;
    process.owner.may_change(&path).map(|()| path)
}

fn open(process: &Process, address: u64, length: u64, options: u64) -> Result<u64, Error> {
    const ALL: u64 = abi::OPEN_WRITE | abi::OPEN_CREATE | abi::OPEN_AT_END;
    let writable = options & abi::OPEN_WRITE != 0;
    let create = options & abi::OPEN_CREATE != 0;
    if options & !ALL != 0 || create && !writable {
        return Err(Error::BadValue);
    }
    let path = path(process, address, length)?;
    if writable {
        process.owner.may_change(&path)?;
    } else {
        process.owner.may_read(&path)?;
    }
    let mut end = 0;
    let item = match files::open(&path, create)? {
        Opened::File(file) => {
            if options & abi::OPEN_AT_END != 0 {
                end = file.info()?.size;
            }
            Item::File(file)
        }
        Opened::Folder(items) => Item::Folder(items),
    };
    let handle = Handle::new(item, writable);
    handle.position.store(end, Ordering::Relaxed);
    process.add_handle(handle)
}

fn read(handle: &Handle, offset: u64, into: &mut [u8]) -> Result<usize, Error> {
    match &handle.item {
        Item::File(file) if offset == abi::CONTINUE => {
            let length = file.read(handle.position.load(Ordering::Relaxed), into)?;
            handle.position.fetch_add(length as u64, Ordering::Relaxed);
            Ok(length)
        }
        Item::File(file) => file.read(offset, into),
        Item::Console => console::read(into),
        Item::Reader(pipe) => pipe.read(into),
        _ => Err(Error::WrongKind),
    }
}

fn write(process: &Process, handle: &Handle, offset: u64, from: &[u8]) -> Result<(), Error> {
    if !handle.writable {
        return Err(Error::ReadOnly);
    }
    match &handle.item {
        Item::File(file) => {
            let offset = match offset {
                // Several programs may share the file, so take the place first.
                abi::CONTINUE => handle.position.fetch_add(from.len() as u64, Ordering::Relaxed),
                offset => offset,
            };
            file.write(offset, from)
        }
        Item::Console => {
            // Short pieces, so that keys and drawing do not have to wait.
            let write = if process.foreground { console::write } else { console::write_behind };
            from.chunks(4096).for_each(write);
            Ok(())
        }
        Item::Writer(pipe) => pipe.write(from),
        Item::Sound(sound) => sound.write(from),
        Item::Text(text) => {
            const LONGEST: usize = 1000;
            let more = String::from_utf8_lossy(from);
            let mut text = text.lock();
            if text.len() + more.len() <= LONGEST {
                text.push_str(&more);
            }
            Ok(())
        }
        _ => Err(Error::WrongKind),
    }
}

fn changeable_file(handle: &Handle) -> Result<&File, Error> {
    match &handle.item {
        Item::File(file) if handle.writable => Ok(file),
        Item::File(_) => Err(Error::ReadOnly),
        _ => Err(Error::WrongKind),
    }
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
    let Item::Folder(items) = &handle.item else { return Err(Error::WrongKind) };
    let item = usize::try_from(index).ok().and_then(|index| items.get(index));
    let Some((name, info)) = item else { return Ok(0) };
    process.write(address, &info.to_bytes())?;
    process.write(address + Info::SIZE as u64, name.as_bytes())?;
    Ok((Info::SIZE + name.len()) as u64)
}

/// Starts a program as described by an `abi::Start`.
fn start(process: &Process, address: u64) -> Result<u64, Error> {
    let mut bytes = [0; abi::Start::SIZE];
    process.read(address, &mut bytes)?;
    let request = abi::Start::from_bytes(&bytes);
    if request.options & !abi::START_IN_BACKGROUND != 0 {
        return Err(Error::BadValue);
    }
    let path = path(process, request.path[0], request.path[1])?;
    let [start, length] = request.arguments;
    let arguments = text(process, start, length, abi::LONGEST_ARGUMENTS)?;
    let streams: Vec<_> =
        request.streams.iter().map(|&number| process.handle(number)).collect::<Result<_, _>>()?;
    let streams = streams.try_into().map_err(|_| Error::BadValue)?;
    let file = files::read(&path, abi::MEMORY_LIMIT)?;
    let program = Process::start(Launch {
        name: path.rsplit('/').next().unwrap_or(&path),
        file: &file,
        owner: Owner::of(&path),
        arguments: &arguments,
        streams,
        folder: process.folder(),
        foreground: process.foreground && request.options & abi::START_IN_BACKGROUND == 0,
    })
    .map_err(|e| match e {
        StartError::File(e) => e,
        StartError::Damaged => Error::NotAProgram,
        StartError::OutOfMemory => Error::OutOfMemory,
        StartError::TooMany => Error::TooManyPrograms,
    })?;
    let handle = Handle::new(Item::Process(program.clone()), false);
    process.add_handle(handle).inspect_err(|_| program.stop(Ending::Stopped))
}

/// Waits for a program and describes how it ended.
fn wait(process: &Process, handle: u64, address: u64, length: u64) -> Result<u64, Error> {
    if length < abi::LONGEST_ENDING as u64 {
        return Err(Error::BadValue);
    }
    let handle = process.handle(handle)?;
    let Item::Process(program) = &handle.item else { return Err(Error::WrongKind) };
    let (kind, code, reason) = match program.wait()? {
        Ending::Finished(code) => (abi::FINISHED, code, String::new()),
        Ending::Fault(reason) => (abi::CRASHED, 0, reason),
        Ending::Stopped => (abi::STOPPED, 0, String::new()),
    };
    let mut bytes = Vec::from([kind]);
    bytes.extend(code.to_le_bytes());
    bytes.extend(reason.bytes().take(abi::LONGEST_ENDING - bytes.len()));
    process.write(address, &bytes)?;
    Ok(bytes.len() as u64)
}

fn shared_memory(process: &Process, number: u64) -> Result<Arc<SharedMemory>, Error> {
    match &process.handle(number)?.item {
        Item::Shared(shared) => Ok(shared.clone()),
        _ => Err(Error::WrongKind),
    }
}

/// Copies the next message to a program. Memory that comes with it gets a new
/// handle, whose number goes to the address in `d`.
fn receive(process: &Process, handle: u64, b: u64, c: u64, d: u64) -> Result<u64, Error> {
    let handle = process.handle(handle)?;
    let message = match &handle.item {
        Item::Channel(channel) => channel.receive(usize::try_from(c).unwrap_or(usize::MAX))?,
        Item::Network(card) => {
            if c < abi::LONGEST_FRAME as u64 {
                return Err(Error::BadValue);
            }
            let mut frame = [0; abi::LONGEST_FRAME];
            let length = card.receive(&mut frame)?;
            process.write(b, &frame[..length])?;
            return Ok(length as u64);
        }
        Item::Screen(owner) => {
            if c < abi::InputEvent::SIZE as u64 {
                return Err(Error::BadValue);
            }
            Message { bytes: owner.next_event()?.to_bytes().into(), shared: None }
        }
        _ => return Err(Error::WrongKind),
    };
    process.write(b, &message.bytes)?;
    let shared = match message.shared {
        Some(shared) => process.add_handle(Handle::new(Item::Shared(shared), true))?,
        None => abi::NO_HANDLE,
    };
    if d != 0 {
        process.write(d, &shared.to_le_bytes())?;
    }
    Ok(message.bytes.len() as u64)
}

/// Waits until one of several handles has something, and returns its index.
fn wait_any(process: &Process, address: u64, count: u64, until: u64) -> Result<u64, Error> {
    if count > abi::OPEN_LIMIT as u64 {
        return Err(Error::BadValue);
    }
    let mut numbers = files::buffer(count as usize * 8)?;
    process.read(address, &mut numbers)?;
    let handles: Vec<_> = numbers
        .as_chunks::<8>()
        .0
        .iter()
        .map(|number| process.handle(u64::from_le_bytes(*number)))
        .collect::<Result<_, _>>()?;
    let lists: Vec<_> = handles
        .iter()
        .map(|handle| match &handle.item {
            Item::Channel(channel) => Ok(channel.changed()),
            Item::Listener(listener) => Ok(listener.changed()),
            Item::Screen(owner) => Ok(owner.changed()),
            Item::Network(card) => Ok(card.changed()),
            Item::Reader(reader) => Ok(reader.changed()),
            Item::Process(program) => Ok(program.watchers()),
            _ => Err(Error::WrongKind),
        })
        .collect::<Result<_, _>>()?;
    let ready = || {
        handles.iter().position(|handle| match &handle.item {
            Item::Channel(channel) => channel.is_ready(),
            Item::Listener(listener) => listener.is_ready(),
            Item::Screen(owner) => owner.is_ready(),
            Item::Network(card) => card.is_ready(),
            Item::Reader(reader) => reader.is_ready(),
            Item::Process(program) => program.is_over(),
            _ => false,
        })
    };
    let until = (until != abi::FOREVER).then_some(until);
    let index = streams::wait_for_any(&lists, until, ready)?.ok_or(Error::NotReady)?;
    Ok(index as u64)
}
