//! Asks the programs of the firmware about batteries and temperatures. The kernel
//! starts it once. It ends if the computer has nothing to tell.
#![no_std]
#![no_main]

extern crate alloc;

use luxe_firmware::Hardware;
use luxe_sdk::{fail, print, sleep, time};

luxe_sdk::program!(main);

struct Computer(luxe_sdk::firmware::Firmware);

impl Hardware for Computer {
    fn read_memory(&self, address: u64, into: &mut [u8]) -> bool {
        self.0.read_memory(address, into).is_ok()
    }

    // What the kernel does not allow has no effect.
    fn write_memory(&self, address: u64, from: &[u8]) {
        let _ = self.0.write_memory(address, from);
    }

    fn read_port(&self, port: u16, width: u8) -> u32 {
        self.0.read_port(port, width).unwrap_or(u32::MAX)
    }

    fn write_port(&self, port: u16, width: u8, value: u32) {
        let _ = self.0.write_port(port, width, value);
    }

    fn read_pci(&self, address: (u8, u8, u8), register: u16, width: u8) -> u32 {
        let Ok(register) = u8::try_from(register) else { return u32::MAX };
        let value = self.0.read_pci(address, register & !3) >> (8 * (register & 3));
        match width {
            1 => value & 0xff,
            2 => value & 0xffff,
            _ => value,
        }
    }

    fn time(&self) -> u64 {
        time()
    }

    fn sleep(&self, micros: u64) {
        sleep(micros);
    }
}

fn main() {
    const PAUSE: u64 = 15_000_000;
    let take = luxe_sdk::firmware::Firmware::take;
    let computer = match take() {
        Ok(computer) => computer,
        Err(e) => fail!("The firmware cannot be asked: {e}"),
    };
    let Ok(root) = computer.root() else { fail!("There are no tables.") };
    let start = time();
    let Some(firmware) = luxe_firmware::Firmware::new(Computer(computer), root) else {
        print!("no battery and no sensors, found out in {} us", time() - start);
        return;
    };
    loop {
        firmware.hardware().0.report(&firmware.read().to_text()).ok();
        sleep(PAUSE);
    }
}
