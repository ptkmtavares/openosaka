//! The calendar date of a session, which the rules read as `f.month`, `f.day` and `f.weekday`. It is an input of the
//! world like its seed: the front end gives it and tells the world when it changes.

use std::fmt;
use std::str::FromStr;

/// The days of a month, February counted without the leap day.
const MONTH_DAYS: [u8; 12] = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
/// The years a date can name.
const YEARS: std::ops::RangeInclusive<u16> = 1970..=9999;
/// The days from 0000-03-01 to 1970-01-01 in the proleptic Gregorian calendar.
const EPOCH_FROM_MARCH_ERA: u64 = 719_468;
/// The days of 400 Gregorian years, after which the calendar repeats.
const ERA_DAYS: u64 = 146_097;

/// A day of the Gregorian calendar, from 1970 on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Date {
    year: u16,
    month: u8,
    day: u8,
}

impl Date {
    /// The date of a world that is given none, as debug worlds and tests are: Monday 4 June 2001, no holiday.
    pub const FIXED: Self = Self { year: 2001, month: 6, day: 4 };

    /// The date, or `None` when the calendar has no such day or `year` is before 1970 or after 9999.
    pub fn new(year: u16, month: u8, day: u8) -> Option<Self> {
        let leap = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
        let days = MONTH_DAYS.get(usize::from(month.checked_sub(1)?))? + u8::from(month == 2 && leap);
        (YEARS.contains(&year) && (1..=days).contains(&day)).then_some(Self { year, month, day })
    }

    /// The date `days` days after 1 January 1970, or `None` after 9999.
    pub fn from_unix_days(days: u64) -> Option<Self> {
        // Howard Hinnant's `civil_from_days`: years that start on 1 March put the leap day at their end.
        let shifted = days.checked_add(EPOCH_FROM_MARCH_ERA)?;
        let (era, of_era) = (shifted / ERA_DAYS, shifted % ERA_DAYS);
        let year_of_era = (of_era - of_era / 1460 + of_era / 36_524 - of_era / (ERA_DAYS - 1)) / 365;
        let of_year = of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
        let march_month = (5 * of_year + 2) / 153;
        let day = of_year - (153 * march_month + 2) / 5 + 1;
        let month = if march_month < 10 { march_month + 3 } else { march_month - 9 };
        let year = year_of_era + era * 400 + u64::from(month <= 2);
        Self::new(u16::try_from(year).ok()?, u8::try_from(month).ok()?, u8::try_from(day).ok()?)
    }

    /// The year, 1970 to 9999.
    pub fn year(self) -> u16 {
        self.year
    }

    /// The month, 1 to 12.
    pub fn month(self) -> u8 {
        self.month
    }

    /// The day of the month, 1 to 31.
    pub fn day(self) -> u8 {
        self.day
    }

    /// The day of the week, 1 for Sunday to 7 for Saturday, as Lua's `os.date` counts it.
    pub fn weekday(self) -> u8 {
        // Sakamoto's method: the offsets of the months in a year that starts on 1 March.
        const OFFSETS: [u16; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
        let year = self.year - u16::from(self.month < 3);
        let sum =
            year + year / 4 - year / 100 + year / 400 + OFFSETS[usize::from(self.month - 1)] + u16::from(self.day);
        (sum % 7) as u8 + 1
    }
}

impl fmt::Display for Date {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

/// A text that is no date.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidDate(String);

impl fmt::Display for InvalidDate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "`{}` is not a date from 1970 to 9999 written as YYYY-MM-DD", self.0)
    }
}

impl std::error::Error for InvalidDate {}

impl FromStr for Date {
    type Err = InvalidDate;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let parsed = || {
            let mut parts = text.split('-');
            let mut part = |width: usize| {
                let part =
                    parts.next().filter(|part| part.len() == width && part.bytes().all(|b| b.is_ascii_digit()))?;
                part.parse::<u16>().ok()
            };
            let (year, month, day) = (part(4)?, part(2)?, part(2)?);
            parts.next().is_none().then(|| Self::new(year, u8::try_from(month).ok()?, u8::try_from(day).ok()?))?
        };
        parsed().ok_or_else(|| InvalidDate(text.to_owned()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_read_written_and_named_by_their_weekday() {
        for (text, weekday) in
            [("1970-01-01", 5), ("2000-02-29", 3), ("2001-06-04", 2), ("2024-12-31", 3), ("2026-07-07", 3)]
        {
            let date: Date = text.parse().unwrap();
            assert_eq!((date.to_string().as_str(), date.weekday()), (text, weekday));
        }
        assert_eq!(Date::FIXED.to_string().parse(), Ok(Date::FIXED));
        for text in ["2001-02-29", "1900-01-01", "2001-13-01", "2001-6-4", "2001-06-04-1", "+001-06-04", "today"] {
            assert!(text.parse::<Date>().is_err(), "{text}");
        }
    }

    #[test]
    fn days_since_1970_count_leap_years() {
        for (days, text) in [(0, "1970-01-01"), (11_016, "2000-02-29"), (11_017, "2000-03-01"), (20_641, "2026-07-07")]
        {
            assert_eq!(Date::from_unix_days(days).unwrap().to_string(), text);
        }
    }
}
