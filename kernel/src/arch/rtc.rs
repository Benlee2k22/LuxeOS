//! The battery-powered clock on the mainboard. Only read once, at start-up.

use luxe_abi::Date;

use super::port::Port;

/// Reads the clock, which PCs usually set to local time. Returns `None` if its
/// answer makes no sense.
pub fn read() -> Option<Date> {
    // SAFETY: only start-up code uses these ports. They cannot change memory.
    let (select, data) = unsafe { (Port::new(0x70), Port::new(0x71)) };
    let register = |number: u8| {
        select.write(number);
        data.read()
    };
    let read_all = || {
        // The values are not reliable while the clock moves on.
        for _ in 0..100_000 {
            if register(0x0a) & 1 << 7 == 0 {
                break;
            }
        }
        [0x00, 0x02, 0x04, 0x07, 0x08, 0x09].map(register)
    };
    let mut values = read_all();
    // Two equal answers cannot come from the middle of a change.
    for _ in 0..10 {
        let again = read_all();
        if again == values {
            break;
        }
        values = again;
    }

    let mode = register(0x0b);
    let afternoon = values[2] & 1 << 7 != 0;
    values[2] &= 0x7f;
    if mode & 1 << 2 == 0 {
        // Each half of the byte is a decimal digit.
        values = values.map(|v| (v >> 4) * 10 + (v & 15));
    }
    let [second, minute, mut hour, day, month, year] = values;
    if mode & 1 << 1 == 0 {
        hour = hour % 12 + if afternoon { 12 } else { 0 };
    }
    let date = Date { year: 2000 + u16::from(year), month, day, hour, minute, second };
    let valid = (1..=12).contains(&month) && (1..=31).contains(&day) && hour < 24 && minute < 60;
    valid.then_some(date)
}
