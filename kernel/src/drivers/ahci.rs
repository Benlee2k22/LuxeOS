//! SATA disks behind an AHCI controller. VirtualBox and most PCs have one.

use alloc::boxed::Box;
use alloc::vec::Vec;

use luxe_block::{BlockDevice, DiskError, SECTOR, check_range};
use luxe_pci::Device;

use super::{Buffer, Disk, Problem, Registers, Signal, in_parts, wait_until};

/// Registers of the controller.
const CAPABILITIES: u64 = 0x00;
const CONTROL: u64 = 0x04;
const INTERRUPT_STATUS: u64 = 0x08;
const PORTS: u64 = 0x0c;
const CAPABILITIES2: u64 = 0x24;
const HANDOFF: u64 = 0x28;

/// Registers of a port, relative to its start.
const LIST: u64 = 0x00;
const RECEIVED: u64 = 0x08;
const PORT_INTERRUPTS: u64 = 0x10;
const PORT_INTERRUPTS_ON: u64 = 0x14;
const COMMAND: u64 = 0x18;
const TASK: u64 = 0x20;
const SIGNATURE: u64 = 0x24;
const LINK: u64 = 0x28;
const ERRORS: u64 = 0x30;
const ISSUE: u64 = 0x38;

const START: u32 = 1;
const RECEIVE: u32 = 1 << 4;
const RECEIVING: u32 = 1 << 14;
const RUNNING: u32 = 1 << 15;
const TASK_ERROR: u32 = 1 << 30;

const READ: u8 = 0x25;
const WRITE: u8 = 0x35;
const FLUSH: u8 = 0xea;
const IDENTIFY: u8 = 0xec;

/// Layout of the control buffer: command list, received answers, table.
const RECEIVED_AT: usize = 0x400;
const TABLE_AT: usize = 0x500;
const DATA_SIZE: usize = 64 * 1024;

struct Port {
    controller: Registers,
    /// Start of the port registers.
    base: u64,
    index: u32,
    control: Buffer,
    data: Buffer,
    signal: Signal,
    sectors: u64,
}

pub fn start(device: &Device, disks: &mut Vec<Disk>) -> Result<(), Problem> {
    device.enable(&mut super::PciPorts);
    let controller = Registers::map(device, 5, 0x1100)?;
    // Take over from the firmware, where it knows that step.
    if controller.read::<u32>(CAPABILITIES2) & 1 != 0 {
        controller.write(HANDOFF, controller.read::<u32>(HANDOFF) | 1 << 1);
        // Some firmware never lets go. Go on after a second anyway.
        let _ = wait_until(|| controller.read::<u32>(HANDOFF) & 1 == 0);
    }
    // AHCI mode on, interrupts on.
    controller.write(CONTROL, controller.read::<u32>(CONTROL) | 1 << 31 | 1 << 1);
    let has_wide_addresses = controller.read::<u32>(CAPABILITIES) & 1 << 31 != 0;
    let ports: u32 = controller.read(PORTS);
    // The firmware may have left ports on that nobody will use. Their interrupts
    // would never end.
    for index in (0u32..32).filter(|index| ports & 1 << index != 0) {
        let base = 0x100 + u64::from(index) * 0x80;
        controller.write(base + PORT_INTERRUPTS_ON, 0u32);
        controller.write(base + PORT_INTERRUPTS, u32::MAX);
    }
    controller.write(INTERRUPT_STATUS, u32::MAX);
    for index in (0..32).filter(|index| ports & 1 << index != 0) {
        const CONNECTED: u32 = 3;
        const SATA_DISK: u32 = 0x101;
        let base = 0x100 + u64::from(index) * 0x80;
        if controller.read::<u32>(base + LINK) & 0xf != CONNECTED
            || controller.read::<u32>(base + SIGNATURE) != SATA_DISK
        {
            continue;
        }
        let mut port = Port {
            controller,
            base,
            index,
            control: Buffer::new(0x1000)?,
            data: Buffer::new(DATA_SIZE)?,
            // All ports share the first message. Later ones find their answers
            // by looking.
            signal: if disks.is_empty() { Signal::connect_or_line(device) } else { Signal(None) },
            sectors: 0,
        };
        if !has_wide_addresses && (port.control.address | port.data.address) >> 32 != 0 {
            return Err("it cannot reach the memory it was given");
        }
        port.set_up()?;
        disks.push(Disk { kind: "SATA", device: Box::new(port) });
    }
    Ok(())
}

impl Port {
    fn read(&self, register: u64) -> u32 {
        self.controller.read(self.base + register)
    }

    fn write(&self, register: u64, value: u32) {
        self.controller.write(self.base + register, value);
    }

    fn set_up(&mut self) -> Result<(), Problem> {
        self.stop()?;
        self.controller.write(self.base + LIST, self.control.address);
        self.controller.write(self.base + RECEIVED, self.control.address + RECEIVED_AT as u64);
        self.restart()?;

        self.command(IDENTIFY, 0, SECTOR, false).map_err(|_| "it did not say what it is")?;
        let word = |index: usize| u64::from(self.data.read::<u16>(index * 2));
        let has_long_addresses = word(83) & 1 << 10 != 0;
        // Bit 12 of a valid word 106: sectors larger than 512 bytes.
        let has_large_sectors = word(106) >> 14 == 1 && word(106) & 1 << 12 != 0;
        if !has_long_addresses || has_large_sectors {
            return Err("this type of disk is not supported yet");
        }
        self.sectors = word(100) | word(101) << 16 | word(102) << 32 | word(103) << 48;
        Ok(())
    }

    fn stop(&self) -> Result<(), Problem> {
        self.write(COMMAND, self.read(COMMAND) & !START);
        wait_until(|| self.read(COMMAND) & RUNNING == 0)?;
        self.write(COMMAND, self.read(COMMAND) & !RECEIVE);
        wait_until(|| self.read(COMMAND) & RECEIVING == 0)
    }

    fn restart(&self) -> Result<(), Problem> {
        const BUSY_OR_WAITING: u32 = 1 << 7 | 1 << 3;
        self.write(ERRORS, u32::MAX);
        self.write(PORT_INTERRUPTS, u32::MAX);
        self.write(COMMAND, self.read(COMMAND) | RECEIVE);
        wait_until(|| self.read(TASK) & BUSY_OR_WAITING == 0)?;
        self.write(COMMAND, self.read(COMMAND) | START);
        Ok(())
    }

    /// Carries out one command with the data buffer.
    fn command(
        &self,
        command: u8,
        sector: u64,
        bytes: usize,
        write: bool,
    ) -> Result<(), DiskError> {
        let table = self.control.address + TABLE_AT as u64;
        // Five words of command, direction, and one piece of data if any.
        let pieces = u32::from(bytes > 0);
        self.control.write(0, 5 | u32::from(write) << 6 | pieces << 16);
        self.control.write(4, 0u32);
        self.control.write(8, table);

        let [l0, l1, l2, l3, l4, l5, ..] = sector.to_le_bytes();
        let [count0, count1, ..] = (bytes / SECTOR).to_le_bytes();
        let frame: [u8; 20] = [
            0x27,
            0x80,
            command,
            0,
            l0,
            l1,
            l2,
            1 << 6,
            l3,
            l4,
            l5,
            0,
            count0,
            count1,
            0,
            0,
            0,
            0,
            0,
            0,
        ];
        for (index, byte) in frame.into_iter().enumerate() {
            self.control.write(TABLE_AT + index, byte);
        }
        if bytes > 0 {
            self.control.write(TABLE_AT + 0x80, self.data.address);
            self.control.write(TABLE_AT + 0x88, 0u32);
            self.control.write(TABLE_AT + 0x8c, bytes as u32 - 1);
        }

        // Old notices would keep the controller from sending a new one.
        self.write(PORT_INTERRUPTS, u32::MAX);
        self.controller.write(INTERRUPT_STATUS, 1u32 << self.index);
        self.signal.begin();
        // An interrupt for every kind of answer, and for errors.
        self.write(PORT_INTERRUPTS_ON, 0x7dc0_007f);
        self.write(ISSUE, 1);
        let answer = self.signal.wait(|| {
            let interrupts = self.read(PORT_INTERRUPTS);
            let finished = self.read(ISSUE) & 1 == 0;
            if finished || interrupts & TASK_ERROR != 0 {
                // A late notice would find nobody who listens, and keep a shared
                // line busy.
                self.write(PORT_INTERRUPTS_ON, 0);
            }
            // Without this, the controller sends no further interrupts.
            self.write(PORT_INTERRUPTS, interrupts);
            self.controller.write(INTERRUPT_STATUS, 1u32 << self.index);
            if interrupts & TASK_ERROR != 0 {
                Some(Err(DiskError::Failed))
            } else {
                finished.then_some(Ok(()))
            }
        });
        self.write(PORT_INTERRUPTS_ON, 0);
        let result = answer.unwrap_or(Err(DiskError::TimedOut));
        if result.is_err() {
            // The port stops after an error and must be started again.
            let _ = self.stop().and_then(|()| self.restart());
        }
        result
    }
}

impl BlockDevice for Port {
    fn sectors(&self) -> u64 {
        self.sectors
    }

    fn read(&mut self, first: u64, into: &mut [u8]) -> Result<(), DiskError> {
        check_range(self.sectors, first, into.len())?;
        in_parts(first, into.len(), DATA_SIZE, |sector, start, size| {
            self.command(READ, sector, size, false)?;
            self.data.copy_to(&mut into[start..start + size]);
            Ok(())
        })
    }

    fn write(&mut self, first: u64, from: &[u8]) -> Result<(), DiskError> {
        check_range(self.sectors, first, from.len())?;
        in_parts(first, from.len(), DATA_SIZE, |sector, start, size| {
            self.data.copy_from(&from[start..start + size]);
            self.command(WRITE, sector, size, true)
        })
    }

    fn flush(&mut self) -> Result<(), DiskError> {
        self.command(FLUSH, 0, 0, false)
    }
}
