//! Batteries, temperatures and sleep.

use alloc::string::String;
use alloc::vec::Vec;

use luxe_abi::{self as abi, Error};

use crate::harmless;
use crate::system::{Report, report};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Charging,
    Discharging,
    /// Full, or kept at its level.
    Resting,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Battery {
    pub percent: Option<u8>,
    pub state: State,
    /// Until it is full or empty.
    pub minutes: Option<u32>,
}

/// What the computer says about its power. Empty for most desktop computers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Power {
    pub batteries: Vec<Battery>,
    pub is_plugged_in: Option<bool>,
    /// Names and tenths of a degree Celsius.
    pub temperatures: Vec<(String, i32)>,
}

impl Power {
    pub fn read() -> Self {
        let mut power = Self::default();
        for line in report(Report::Power).unwrap_or_default().lines() {
            let mut parts = line.split('\t');
            match (parts.next(), parts.next(), parts.next(), parts.next()) {
                (Some("battery"), Some(percent), Some(state), Some(minutes)) => {
                    let state = match state {
                        "charging" => State::Charging,
                        "discharging" => State::Discharging,
                        _ => State::Resting,
                    };
                    let (percent, minutes) = (percent.parse().ok(), minutes.parse().ok());
                    power.batteries.push(Battery { percent, state, minutes });
                }
                (Some("mains"), Some(answer), ..) => power.is_plugged_in = Some(answer == "yes"),
                (Some("temperature"), Some(name), Some(value), _) => {
                    let value = value.parse().ok().map(|value| (name.into(), value));
                    power.temperatures.extend(value);
                }
                _ => {}
            }
        }
        power
    }

    /// All batteries as if they were one.
    pub fn battery(&self) -> Option<Battery> {
        let first = self.batteries.first()?;
        if self.batteries.len() == 1 {
            return Some(*first);
        }
        let known: Vec<u32> =
            self.batteries.iter().filter_map(|b| b.percent.map(u32::from)).collect();
        let percent = known.iter().sum::<u32>().checked_div(known.len() as u32);
        let has = |state| self.batteries.iter().any(|battery| battery.state == state);
        let state = [State::Charging, State::Discharging].into_iter().find(|&state| has(state));
        Some(Battery {
            percent: percent.map(|percent| percent as u8),
            state: state.unwrap_or(State::Resting),
            minutes: None,
        })
    }

    /// The temperature of the processor, or the highest one if none has that name. In
    /// degrees Celsius.
    pub fn temperature(&self) -> Option<i32> {
        let processor = self.temperatures.iter().find(|(name, _)| name == abi::PROCESSOR);
        let hottest = || self.temperatures.iter().max_by_key(|(_, value)| *value);
        processor.or_else(hottest).map(|(_, value)| (value + 5) / 10)
    }
}

/// Lets the computer sleep. Returns when somebody has woken it.
pub fn sleep() -> Result<(), Error> {
    harmless(abi::POWER, [abi::POWER_SLEEP, 0, 0, 0]).map(|_| ())
}
