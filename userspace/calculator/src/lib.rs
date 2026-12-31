//! Calculates with decimal numbers, so that 0.1 + 0.2 is exactly 0.3.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

mod decimal;

use core::fmt;
use core::iter::Peekable;
use core::str::Chars;

pub use decimal::Decimal;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    /// Something is missing, such as a number after a plus.
    Incomplete,
    DivisionByZero,
    TooLarge,
    /// The root of a negative number.
    NoRoot,
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Incomplete => "Something is missing",
            Self::DivisionByZero => "Cannot divide by zero",
            Self::TooLarge => "The result is too large",
            Self::NoRoot => "Negative numbers have no root",
        })
    }
}

/// Brackets inside of brackets, before giving up.
const DEEPEST: usize = 100;

/// Calculates a line such as `2 × (3 + 4.5) − 10%`.
///
/// `* / -` work as well as `× ÷ −`. A percentage after plus or minus belongs to
/// what stands before it, so `200 + 10%` is 220. Brackets at the end may be
/// left open.
pub fn calculate(line: &str) -> Result<Decimal, Problem> {
    let mut reader = Reader { rest: line.chars().peekable(), depth: 0 };
    let result = reader.sum()?;
    match reader.next_sign() {
        None => Ok(result),
        Some(_) => Err(Problem::Incomplete),
    }
}

struct Reader<'a> {
    rest: Peekable<Chars<'a>>,
    depth: usize,
}

/// A value, and whether it was written as a percentage.
type Part = (Decimal, bool);

impl Reader<'_> {
    fn next_sign(&mut self) -> Option<char> {
        while self.rest.next_if(|c| *c == ' ' || *c == ',').is_some() {}
        self.rest.peek().copied()
    }

    fn sum(&mut self) -> Result<Decimal, Problem> {
        let (mut sum, _) = self.product()?;
        while let Some(sign @ ('+' | '-' | '−')) = self.next_sign() {
            self.rest.next();
            let (mut next, is_percentage) = self.product()?;
            if is_percentage {
                next = sum.times(next)?;
            }
            sum = sum.plus(if sign == '+' { next } else { next.negative() })?;
        }
        Ok(sum)
    }

    fn product(&mut self) -> Result<Part, Problem> {
        let (mut product, mut is_percentage) = self.factor()?;
        loop {
            let sign = self.next_sign();
            match sign {
                Some('*' | '×' | '/' | '÷') => _ = self.rest.next(),
                // A bracket or root right after a number multiplies.
                Some('(' | '√') => {}
                _ => return Ok((product, is_percentage)),
            }
            is_percentage = false;
            let (next, _) = self.factor()?;
            product = match sign {
                Some('/' | '÷') => product.divided_by(next)?,
                _ => product.times(next)?,
            };
        }
    }

    fn factor(&mut self) -> Result<Part, Problem> {
        self.depth += 1;
        if self.depth > DEEPEST {
            return Err(Problem::TooLarge);
        }
        let mut value = match self.next_sign().ok_or(Problem::Incomplete)? {
            '-' | '−' => {
                self.rest.next();
                let (value, is_percentage) = self.factor()?;
                self.depth -= 1;
                return Ok((value.negative(), is_percentage));
            }
            '√' => {
                self.rest.next();
                self.factor()?.0.root()?
            }
            '(' => {
                self.rest.next();
                let value = self.sum()?;
                match self.next_sign() {
                    Some(')') => _ = self.rest.next(),
                    None => {}
                    Some(_) => return Err(Problem::Incomplete),
                }
                value
            }
            _ => self.number()?,
        };
        let mut is_percentage = false;
        loop {
            match self.next_sign() {
                Some('%') => {
                    value = value.divided_by(Decimal::from(100))?;
                    is_percentage = true;
                }
                Some('²') => value = value.times(value)?,
                _ => break,
            }
            self.rest.next();
        }
        self.depth -= 1;
        Ok((value, is_percentage))
    }

    fn number(&mut self) -> Result<Decimal, Problem> {
        let mut number = Decimal::from(0);
        let (mut digits, mut after_point) = (0, None);
        while let Some(c) = self.rest.next_if(|c| c.is_ascii_digit() || *c == '.' || *c == ',') {
            match c.to_digit(10) {
                Some(digit) => {
                    number =
                        number.times(Decimal::from(10))?.plus(Decimal::from(i64::from(digit)))?;
                    digits += 1;
                    after_point = after_point.map(|count: i32| count + 1);
                }
                None if c == '.' && after_point.is_none() => after_point = Some(0),
                // Commas only make long numbers easier to read.
                None if c == ',' => {}
                None => return Err(Problem::Incomplete),
            }
        }
        if digits == 0 {
            return Err(Problem::Incomplete);
        }
        // A number from an earlier result can have a power of ten.
        let mut power = -after_point.unwrap_or(0);
        if self.rest.next_if_eq(&'e').is_some() {
            let is_negative = self.rest.next_if(|c| *c == '-' || *c == '−').is_some();
            let mut value = 0i32;
            while let Some(digit) = self.rest.next_if(char::is_ascii_digit) {
                value = (value * 10 + digit as i32 - '0' as i32).min(100_000);
            }
            power += if is_negative { -value } else { value };
        }
        number.shifted(power)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn show(line: &str) -> String {
        match calculate(line) {
            Ok(value) => value.to_string(),
            Err(problem) => format!("{problem:?}"),
        }
    }

    #[test]
    fn ordinary_sums() {
        for (line, result) in [
            ("0.1 + 0.2", "0.3"),
            ("2 + 3 × 4", "14"),
            ("(2 + 3) × 4", "20"),
            ("10 - 4 - 3", "3"),
            ("-5 + 2", "-3"),
            ("2 × -3", "-6"),
            ("100 / 8 / 2", "6.25"),
            ("1 ÷ 3 × 3", "1"),
            ("2 ÷ 3", "0.666666666666667"),
            ("1,234.5 × 1000", "1,234,500"),
            ("2(3 + 4", "14"),
            ("√2 × √2", "2"),
            ("√(9 + 16)", "5"),
            ("12²", "144"),
            ("-3²", "-9"),
            ("200 + 10%", "220"),
            ("200 − 50%", "100"),
            ("50% × 80", "40"),
            ("5%", "0.05"),
            ("999,999,999 × 999,999,999", "9.99999998e17"),
            ("1.5e20 / 1e20", "1.5"),
            ("1 / 1e12", "1e-12"),
            (".5 + 5.", "5.5"),
            ("0 × -1", "0"),
        ] {
            assert_eq!(show(line), result, "{line}");
        }
    }

    #[test]
    fn problems() {
        for (line, problem) in [
            ("1 +", Problem::Incomplete),
            ("", Problem::Incomplete),
            ("1..2", Problem::Incomplete),
            ("2) + 1", Problem::Incomplete),
            ("1 / 0", Problem::DivisionByZero),
            ("√-4", Problem::NoRoot),
            ("9e999 × 9e999", Problem::TooLarge),
        ] {
            assert_eq!(calculate(line), Err(problem), "{line}");
        }
        assert_eq!(calculate(&"(".repeat(5000)), Err(Problem::TooLarge));
        assert_eq!(calculate(&"-".repeat(5000)), Err(Problem::TooLarge));
    }

    #[test]
    fn random_lines_never_crash() {
        let signs: Vec<char> = "0123456789.,+-×÷()%²√e ".chars().collect();
        let mut random = 5u64;
        for _ in 0..50_000 {
            let mut line = String::new();
            for _ in 0..12 {
                random = random.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                line.push(signs[(random >> 40) as usize % signs.len()]);
            }
            if let Ok(value) = calculate(&line) {
                // What is shown can be used in the next line.
                let again = calculate(&value.to_string());
                assert!(again.is_ok(), "{line} is {value}");
            }
        }
    }
}
