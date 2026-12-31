use alloc::format;
use alloc::string::{String, ToString};
use core::fmt;

use crate::Problem;

/// Digits that are kept while calculating.
const DIGITS: u32 = 18;
/// Digits that are shown. The others hide small errors of rounding.
const SHOWN: u32 = 15;
const LIMIT: i128 = 10i128.pow(DIGITS);
const LARGEST_POWER: i32 = 1000;

/// A decimal number: `digits` times ten to the power of `power`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Decimal {
    digits: i128,
    power: i32,
}

impl From<i64> for Decimal {
    fn from(value: i64) -> Self {
        // This has at most 19 digits, so nothing can be too large.
        Self::new(value.into(), 0).unwrap_or(Self { digits: 0, power: 0 })
    }
}

/// Divides and rounds to the nearest, away from zero in the middle.
fn divide(value: i128, by: i128) -> i128 {
    let half = by.abs() / 2;
    let value = if value < 0 { value - half } else { value + half };
    value / by
}

impl Decimal {
    /// Rounds to the digits that are kept and removes zeros at the end.
    fn new(mut digits: i128, mut power: i32) -> Result<Self, Problem> {
        if digits == 0 {
            return Ok(Self { digits: 0, power: 0 });
        }
        let length = digits.unsigned_abs().ilog10() + 1;
        if length > DIGITS {
            digits = divide(digits, 10i128.pow(length - DIGITS));
            power += (length - DIGITS) as i32;
        }
        while digits % 10 == 0 {
            digits /= 10;
            power += 1;
        }
        if power < -LARGEST_POWER {
            return Ok(Self { digits: 0, power: 0 });
        }
        if power > LARGEST_POWER {
            return Err(Problem::TooLarge);
        }
        Ok(Self { digits, power })
    }

    pub fn is_zero(self) -> bool {
        self.digits == 0
    }

    /// Moves the point.
    pub fn shifted(self, by: i32) -> Result<Self, Problem> {
        Self::new(self.digits, self.power.saturating_add(by))
    }

    pub fn negative(self) -> Self {
        Self { digits: -self.digits, ..self }
    }

    pub fn plus(self, other: Self) -> Result<Self, Problem> {
        if self.is_zero() || other.is_zero() {
            return Ok(if self.is_zero() { other } else { self });
        }
        let (high, low) = if self.power >= other.power { (self, other) } else { (other, self) };
        let distance = (high.power - low.power) as u32;
        // Fill the larger number up with zeros as far as there is room.
        let room = 37 - (high.digits.unsigned_abs().ilog10() + 1);
        let up = distance.min(room);
        let down = distance - up;
        let small = if down > 36 { 0 } else { divide(low.digits, 10i128.pow(down)) };
        Self::new(high.digits * 10i128.pow(up) + small, high.power - up as i32)
    }

    pub fn times(self, other: Self) -> Result<Self, Problem> {
        Self::new(self.digits * other.digits, self.power + other.power)
    }

    pub fn divided_by(self, other: Self) -> Result<Self, Problem> {
        if other.is_zero() {
            return Err(Problem::DivisionByZero);
        }
        if self.is_zero() {
            return Ok(self);
        }
        // Up to 37 digits by up to 18 leaves at least 19.
        let up = 37 - (self.digits.unsigned_abs().ilog10() + 1);
        let digits = divide(self.digits * 10i128.pow(up), other.digits);
        Self::new(digits, self.power - other.power - up as i32)
    }

    pub fn root(self) -> Result<Self, Problem> {
        if self.digits < 0 {
            return Err(Problem::NoRoot);
        }
        // The power must be even to be cut in half.
        let up = 36 - (self.digits.max(1).unsigned_abs().ilog10() + 1);
        let up = up + ((self.power - up as i32) & 1) as u32;
        let digits = (self.digits * 10i128.pow(up)).isqrt();
        Self::new(digits, (self.power - up as i32) / 2)
    }
}

impl fmt::Display for Decimal {
    /// For example `1,234.5`. Very large and very small numbers have a power of
    /// ten.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut rounded = *self;
        let length = if self.is_zero() { 1 } else { self.digits.unsigned_abs().ilog10() + 1 };
        if length > SHOWN {
            let digits = divide(self.digits, 10i128.pow(length - SHOWN));
            let power = self.power + (length - SHOWN) as i32;
            rounded = Self::new(digits, power).unwrap_or(*self);
        }
        let Self { digits, power } = rounded;
        let sign = if digits < 0 { "-" } else { "" };
        let all = digits.unsigned_abs().to_string();
        // Digits before the point.
        let before = all.len() as i32 + power;
        if !(-8..=SHOWN as i32).contains(&before) {
            let (first, rest) = all.split_at(1);
            let point = if rest.is_empty() { "" } else { "." };
            return write!(f, "{sign}{first}{point}{rest}e{}", before - 1);
        }
        let (whole, part): (String, String) = if power >= 0 {
            (format!("{all}{}", "0".repeat(power as usize)), String::new())
        } else if before > 0 {
            (all[..before as usize].into(), all[before as usize..].into())
        } else {
            ("0".into(), format!("{}{all}", "0".repeat(-before as usize)))
        };
        f.write_str(sign)?;
        for (index, digit) in whole.char_indices() {
            if index > 0 && (whole.len() - index) % 3 == 0 {
                f.write_str(",")?;
            }
            write!(f, "{digit}")?;
        }
        if !part.is_empty() {
            write!(f, ".{part}")?;
        }
        Ok(())
    }
}

const _: () = assert!(LIMIT * LIMIT > 0, "products fit");
