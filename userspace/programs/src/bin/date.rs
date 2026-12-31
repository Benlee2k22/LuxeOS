//! Shows date and time, or sets them: `date 2027-01-31 18:30`.
#![no_std]
#![no_main]

use luxe_sdk::abi::Date;
use luxe_sdk::{arguments, fail, print, system};

luxe_sdk::program!(main);

/// Reads numbers with a sign between them.
fn numbers<const N: usize>(text: &str, between: char) -> Option<[u16; N]> {
    let mut words = text.split(between);
    let mut all = [0; N];
    for number in &mut all {
        *number = words.next()?.parse().ok()?;
    }
    words.next().is_none().then_some(all)
}

fn parse(day: &str, time: &str) -> Option<Date> {
    let [year, month, day] = numbers(day, '-')?;
    let [hour, minute] = numbers(time, ':')?;
    let small = |number: u16| u8::try_from(number).ok();
    let (month, day, hour, minute) = (small(month)?, small(day)?, small(hour)?, small(minute)?);
    let date = Date { year, month, day, hour, minute, second: 0 };
    let is_possible = (2020..=2099).contains(&year)
        && (1..=12).contains(&month)
        && (1..=31).contains(&day)
        && hour < 24
        && minute < 60;
    // The 31st of February would come back as another day.
    (is_possible && Date::from_seconds(date.to_seconds()) == date).then_some(date)
}

fn main() {
    let mut words = arguments();
    if let Some(day) = words.next() {
        let time = words.next();
        let Some(date) = time.and_then(|time| parse(&day, &time)) else {
            fail!("Write it like this: date 2027-01-31 18:30");
        };
        if let Err(e) = system::set_date(date.to_seconds()) {
            fail!("Cannot set the clock: {e}");
        }
    }
    print!("{}", system::date());
}
