use core::fmt;

const DAY: u64 = 24 * 60 * 60;

/// A date and time without a time zone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Date {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

fn is_leap(year: u64) -> bool {
    year.is_multiple_of(4) && !year.is_multiple_of(100) || year.is_multiple_of(400)
}

/// Days from the start of the year to the start of a month, counted from 1.
fn days_before(month: u64, leap: bool) -> u64 {
    const DAYS: [u64; 12] = [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334];
    DAYS[month as usize - 1] + u64::from(leap && month > 2)
}

/// Days from the start of 1970 to the start of a year.
fn days_to_year(year: u64) -> u64 {
    let leap_days = |year: u64| year / 4 - year / 100 + year / 400;
    (year - 1970) * 365 + leap_days(year - 1) - leap_days(1969)
}

impl Date {
    /// Counts the seconds since the start of 1970. Earlier dates give 0.
    pub fn to_seconds(self) -> u64 {
        if self.year < 1970 {
            return 0;
        }
        let year = u64::from(self.year);
        let month = u64::from(self.month.clamp(1, 12));
        let days =
            days_to_year(year) + days_before(month, is_leap(year)) + u64::from(self.day.max(1)) - 1;
        days * DAY
            + u64::from(self.hour) * 3600
            + u64::from(self.minute) * 60
            + u64::from(self.second)
    }

    pub fn from_seconds(seconds: u64) -> Self {
        let days = seconds / DAY;
        let time = seconds % DAY;
        // This guess is at most one year too late.
        let mut year = (1970 + days / 365).min(u64::from(u16::MAX));
        while days_to_year(year) > days {
            year -= 1;
        }
        let day_of_year = days - days_to_year(year);
        let leap = is_leap(year);
        let month = (1..=12).rfind(|&m| days_before(m, leap) <= day_of_year).unwrap_or(1);
        Self {
            year: year as u16,
            month: month as u8,
            day: (day_of_year - days_before(month, leap)) as u8 + 1,
            hour: (time / 3600) as u8,
            minute: (time / 60 % 60) as u8,
            second: (time % 60) as u8,
        }
    }
}

impl fmt::Display for Date {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        const MONTHS: [&str; 12] =
            ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
        let month = MONTHS[usize::from(self.month.clamp(1, 12)) - 1];
        write!(f, "{} {month} {} {:02}:{:02}", self.day, self.year, self.hour, self.minute)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_dates() {
        let date = |year, month, day| Date { year, month, day, hour: 0, minute: 0, second: 0 };
        assert_eq!(date(1970, 1, 1).to_seconds(), 0);
        assert_eq!(date(2000, 3, 1).to_seconds(), 951_868_800);
        assert_eq!(date(2026, 12, 30).to_seconds(), 1_798_588_800);
        assert_eq!(date(2100, 3, 1).to_seconds(), 4_107_542_400);
        assert_eq!(date(1900, 1, 1).to_seconds(), 0);
        assert_eq!(date(2026, 12, 30).to_string(), "30 Dec 2026 00:00");
    }

    #[test]
    fn every_day_survives_both_ways() {
        let mut last = Date::from_seconds(0);
        for day in 1..60_000 {
            let seconds = day * DAY + 12_345;
            let date = Date::from_seconds(seconds);
            assert_eq!(date.to_seconds(), seconds);
            let next = date.day == last.day + 1 && date.month == last.month;
            assert!(next || date.day == 1 && last.day >= 28);
            last = date;
        }
    }
}
