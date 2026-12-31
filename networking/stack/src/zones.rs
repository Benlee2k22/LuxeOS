//! Time zones and summer time.

use luxe_abi::Date;

/// When clocks change in a part of the world.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Summer {
    Never,
    Europe,
    America,
    Australia,
    NewZealand,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Zone {
    /// How it is stored in the settings, and shown.
    pub name: &'static str,
    /// Minutes before universal time, in winter.
    minutes: i32,
    summer: Summer,
}

const fn zone(name: &'static str, minutes: i32, summer: Summer) -> Zone {
    Zone { name, minutes, summer }
}

pub const ZONES: [Zone; 28] = [
    zone("Honolulu", -600, Summer::Never),
    zone("Anchorage", -540, Summer::America),
    zone("Los Angeles, Vancouver", -480, Summer::America),
    zone("Phoenix", -420, Summer::Never),
    zone("Denver", -420, Summer::America),
    zone("Chicago", -360, Summer::America),
    zone("Mexico City", -360, Summer::Never),
    zone("New York, Toronto", -300, Summer::America),
    zone("Bogotá, Lima", -300, Summer::Never),
    zone("Halifax", -240, Summer::America),
    zone("São Paulo, Buenos Aires", -180, Summer::Never),
    zone("Universal time", 0, Summer::Never),
    zone("London, Dublin, Lisbon", 0, Summer::Europe),
    zone("Lagos", 60, Summer::Never),
    zone("Berlin, Paris, Rome, Madrid", 60, Summer::Europe),
    zone("Johannesburg", 120, Summer::Never),
    zone("Athens, Helsinki", 120, Summer::Europe),
    zone("Istanbul, Nairobi", 180, Summer::Never),
    zone("Dubai", 240, Summer::Never),
    zone("Karachi", 300, Summer::Never),
    zone("Delhi, Mumbai", 330, Summer::Never),
    zone("Dhaka", 360, Summer::Never),
    zone("Bangkok, Jakarta", 420, Summer::Never),
    zone("Beijing, Singapore, Perth", 480, Summer::Never),
    zone("Tokyo, Seoul", 540, Summer::Never),
    zone("Brisbane", 600, Summer::Never),
    zone("Sydney, Melbourne", 600, Summer::Australia),
    zone("Auckland", 720, Summer::NewZealand),
];

/// Where the choice is stored.
pub const PATH: &str = "/settings/time-zone.txt";
/// London, because Luxe OS comes from the United Kingdom.
const DEFAULT: usize = 12;

const HOUR: i64 = 3600;
const DAY: i64 = 24 * HOUR;

/// The start of the first Sunday on or after a day, in seconds.
fn sunday_from(year: u16, month: u8, day: u8) -> i64 {
    let start = Date { year, month, day, hour: 0, minute: 0, second: 0 }.to_seconds() as i64;
    // The first day of 1970 was a Thursday.
    let weekday = (start / DAY + 4) % 7;
    start + (7 - weekday) % 7 * DAY
}

impl Zone {
    /// Reads the settings. Anything unknown is London.
    pub fn parse(text: &str) -> &'static Self {
        let name = text.trim();
        ZONES.iter().find(|zone| zone.name == name).unwrap_or(&ZONES[DEFAULT])
    }

    /// Turns seconds since 1970 in universal time into local ones.
    pub fn local(&self, universal: u64) -> u64 {
        let now = universal as i64;
        let winter = i64::from(self.minutes) * 60;
        // The year as people in this zone see it.
        let year = Date::from_seconds((now + winter).max(0) as u64).year;
        let between = |start: i64, end: i64| (start..end).contains(&now);
        let is_summer = match self.summer {
            Summer::Never => false,
            // All of Europe at the same moment, one hour after midnight.
            Summer::Europe => {
                between(sunday_from(year, 3, 25) + HOUR, sunday_from(year, 10, 25) + HOUR)
            }
            // At two o'clock on each clock.
            Summer::America => between(
                sunday_from(year, 3, 8) + 2 * HOUR - winter,
                sunday_from(year, 11, 1) + HOUR - winter,
            ),
            // Summer goes over the end of the year there.
            Summer::Australia => !between(
                sunday_from(year, 4, 1) + 2 * HOUR - winter,
                sunday_from(year, 10, 1) + 2 * HOUR - winter,
            ),
            Summer::NewZealand => !between(
                sunday_from(year, 4, 1) + 2 * HOUR - winter,
                sunday_from(year, 9, 24) + 2 * HOUR - winter,
            ),
        };
        (now + winter + if is_summer { HOUR } else { 0 }).max(0) as u64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Local time for a universal time in 2026.
    fn shown(name: &str, month: u8, day: u8, hour: u8, minute: u8) -> String {
        let date = Date { year: 2026, month, day, hour, minute, second: 0 };
        let zone = ZONES.iter().find(|zone| zone.name.starts_with(name)).unwrap();
        let d = Date::from_seconds(zone.local(date.to_seconds()));
        format!("{}.{}. {}:{:02}", d.day, d.month, d.hour, d.minute)
    }

    /// Compared with the tz database.
    #[test]
    fn clocks_change_at_the_right_moment() {
        for (name, (month, day, hour, minute), local) in [
            ("London", (1, 15, 12, 0), "15.1. 12:00"),
            ("London", (3, 29, 0, 59), "29.3. 0:59"),
            ("London", (3, 29, 1, 0), "29.3. 2:00"),
            ("London", (10, 25, 0, 59), "25.10. 1:59"),
            ("London", (10, 25, 1, 0), "25.10. 1:00"),
            ("Berlin", (7, 1, 22, 30), "2.7. 0:30"),
            ("New York", (3, 8, 6, 59), "8.3. 1:59"),
            ("New York", (3, 8, 7, 0), "8.3. 3:00"),
            ("New York", (11, 1, 5, 59), "1.11. 1:59"),
            ("New York", (11, 1, 6, 0), "1.11. 1:00"),
            ("Phoenix", (7, 1, 12, 0), "1.7. 5:00"),
            ("Sydney", (1, 1, 0, 0), "1.1. 11:00"),
            ("Sydney", (4, 4, 15, 59), "5.4. 2:59"),
            ("Sydney", (4, 4, 16, 0), "5.4. 2:00"),
            ("Sydney", (10, 3, 16, 0), "4.10. 3:00"),
            ("Auckland", (4, 4, 14, 0), "5.4. 2:00"),
            ("Auckland", (9, 26, 13, 59), "27.9. 1:59"),
            ("Auckland", (9, 26, 14, 0), "27.9. 3:00"),
            ("Delhi", (12, 31, 18, 45), "1.1. 0:15"),
        ] {
            assert_eq!(shown(name, month, day, hour, minute), local, "{name} {month}/{day}");
        }
    }

    #[test]
    fn names_lead_back_to_zones() {
        assert!(ZONES.iter().all(|zone| Zone::parse(zone.name) == zone));
        assert_eq!(Zone::parse("nowhere").name, "London, Dublin, Lisbon");
    }
}
