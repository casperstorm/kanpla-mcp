//! Calendar dates without a date-time dependency.
//!
//! Kanpla keys each day's menu by the Unix timestamp of that day's UTC
//! midnight, so a [`Date`] is stored as a day count since 1970-01-01 and the
//! civil (year, month, day) form is derived when needed.

use std::borrow::Cow;
use std::fmt;
use std::str::FromStr;
use std::time::{SystemTime, UNIX_EPOCH};

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

const SECONDS_PER_DAY: i64 = 86_400;
const SECONDS_PER_HOUR: i64 = 3_600;

/// A calendar day in the proleptic Gregorian calendar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Date {
    days_since_epoch: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
pub enum Weekday {
    Sunday,
    Monday,
    Tuesday,
    Wednesday,
    Thursday,
    Friday,
    Saturday,
}

impl Date {
    /// Returns `None` unless the arguments name a real day in years 1–9999.
    pub fn from_ymd(year: i32, month: u32, day: u32) -> Option<Self> {
        if !(1..=9999).contains(&year) || !(1..=12).contains(&month) || day == 0 {
            return None;
        }
        let date = Self {
            days_since_epoch: days_from_civil(year, month, day),
        };
        // An out-of-range day (31 April, 29 February in a common year) rolls
        // into the next month, so it does not survive the round trip.
        (date.ymd() == (year, month, day)).then_some(date)
    }

    /// The UTC calendar day containing the given Unix timestamp.
    pub fn from_unix_seconds(seconds: i64) -> Self {
        Self {
            days_since_epoch: seconds.div_euclid(SECONDS_PER_DAY),
        }
    }

    /// Today's date in Denmark, where Kanpla's canteens are.
    pub fn today_in_copenhagen(now: SystemTime) -> Self {
        let unix = match now.duration_since(UNIX_EPOCH) {
            Ok(elapsed) => i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX),
            Err(_) => 0,
        };
        Self::from_unix_seconds(unix.saturating_add(copenhagen_utc_offset(unix)))
    }

    /// The day before this one.
    pub fn previous(self) -> Self {
        Self {
            days_since_epoch: self.days_since_epoch - 1,
        }
    }

    /// The day after this one.
    pub fn next(self) -> Self {
        Self {
            days_since_epoch: self.days_since_epoch + 1,
        }
    }

    pub fn ymd(self) -> (i32, u32, u32) {
        civil_from_days(self.days_since_epoch)
    }

    pub fn weekday(self) -> Weekday {
        // 1970-01-01 was a Thursday.
        match (self.days_since_epoch + 4).rem_euclid(7) {
            0 => Weekday::Sunday,
            1 => Weekday::Monday,
            2 => Weekday::Tuesday,
            3 => Weekday::Wednesday,
            4 => Weekday::Thursday,
            5 => Weekday::Friday,
            _ => Weekday::Saturday,
        }
    }

    fn unix_midnight(self) -> i64 {
        self.days_since_epoch * SECONDS_PER_DAY
    }

    fn plus_days(self, days: i64) -> Self {
        Self {
            days_since_epoch: self.days_since_epoch + days,
        }
    }
}

/// Central European Time: UTC+1, or UTC+2 between 01:00 UTC on the last
/// Sunday of March and 01:00 UTC on the last Sunday of October.
fn copenhagen_utc_offset(unix: i64) -> i64 {
    let (year, _, _) = Date::from_unix_seconds(unix).ymd();
    let transition = |month| last_sunday(year, month).unix_midnight() + SECONDS_PER_HOUR;
    if (transition(3)..transition(10)).contains(&unix) {
        2 * SECONDS_PER_HOUR
    } else {
        SECONDS_PER_HOUR
    }
}

/// The last Sunday of a 31-day month.
fn last_sunday(year: i32, month: u32) -> Date {
    let last_day = Date {
        days_since_epoch: days_from_civil(year, month, 31),
    };
    last_day.plus_days(-(last_day.days_since_epoch + 4).rem_euclid(7))
}

// Both conversions follow Howard Hinnant's `days_from_civil` and
// `civil_from_days` (https://howardhinnant.github.io/date_algorithms.html).
// They count in 400-year eras with the year starting on 1 March, which puts
// the leap day at the end of the year.

fn days_from_civil(year: i32, month: u32, day: u32) -> i64 {
    let year = i64::from(year) - i64::from(month <= 2);
    let month = i64::from(month);
    let era = year.div_euclid(400);
    let year_of_era = year.rem_euclid(400);
    let month_from_march = if month > 2 { month - 3 } else { month + 9 };
    let day_of_year = (153 * month_from_march + 2) / 5 + i64::from(day) - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

fn civil_from_days(days: i64) -> (i32, u32, u32) {
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_from_march = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_from_march + 2) / 5 + 1;
    let month = if month_from_march < 10 {
        month_from_march + 3
    } else {
        month_from_march - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    // Saturate rather than wrap for timestamps absurdly far from the present;
    // month and day are always within 1..=12 and 1..=31.
    (
        i32::try_from(year).unwrap_or(i32::MAX),
        u32::try_from(month).unwrap_or(1),
        u32::try_from(day).unwrap_or(1),
    )
}

impl fmt::Display for Date {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (year, month, day) = self.ymd();
        write!(f, "{year:04}-{month:02}-{day:02}")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParseDateError;

impl fmt::Display for ParseDateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("expected a calendar date formatted as YYYY-MM-DD")
    }
}

impl std::error::Error for ParseDateError {}

impl FromStr for Date {
    type Err = ParseDateError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let bytes = text.as_bytes();
        let well_formed = bytes.len() == 10
            && bytes.iter().enumerate().all(|(index, byte)| match index {
                4 | 7 => *byte == b'-',
                _ => byte.is_ascii_digit(),
            });
        if !well_formed {
            return Err(ParseDateError);
        }
        // The shape check above guarantees ASCII, so slicing is safe.
        let year = text[0..4].parse().map_err(|_| ParseDateError)?;
        let month = text[5..7].parse().map_err(|_| ParseDateError)?;
        let day = text[8..10].parse().map_err(|_| ParseDateError)?;
        Self::from_ymd(year, month, day).ok_or(ParseDateError)
    }
}

impl Serialize for Date {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Date {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = Cow::<str>::deserialize(deserializer)?;
        text.parse().map_err(serde::de::Error::custom)
    }
}

impl JsonSchema for Date {
    fn inline_schema() -> bool {
        true
    }

    fn schema_name() -> Cow<'static, str> {
        "Date".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "type": "string",
            "format": "date",
            "pattern": r"^\d{4}-\d{2}-\d{2}$"
        })
    }
}

/// An inclusive, non-empty span of days.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DateRange {
    first: Date,
    last: Date,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DateRangeError {
    EndsBeforeStart,
    TooLong,
}

impl DateRange {
    pub fn first(self) -> Date {
        self.first
    }

    pub fn last(self) -> Date {
        self.last
    }

    pub fn contains(self, date: Date) -> bool {
        (self.first..=self.last).contains(&date)
    }

    /// The longest range a single request may cover.
    pub const MAX_DAYS: i64 = 31;

    pub fn new(first: Date, last: Date) -> Result<Self, DateRangeError> {
        let days = last.days_since_epoch - first.days_since_epoch + 1;
        if days < 1 {
            Err(DateRangeError::EndsBeforeStart)
        } else if days > Self::MAX_DAYS {
            Err(DateRangeError::TooLong)
        } else {
            Ok(Self { first, last })
        }
    }

    pub fn single(day: Date) -> Self {
        Self {
            first: day,
            last: day,
        }
    }

    pub fn days(self) -> impl Iterator<Item = Date> {
        (self.first.days_since_epoch..=self.last.days_since_epoch)
            .map(|days_since_epoch| Date { days_since_epoch })
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn date(text: &str) -> Date {
        text.parse().unwrap()
    }

    fn at(unix: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(unix)
    }

    #[test]
    fn round_trips_through_text() {
        for text in ["1970-01-01", "2000-02-29", "2026-12-09", "2028-02-29"] {
            assert_eq!(date(text).to_string(), text);
        }
    }

    #[test]
    fn knows_the_epoch() {
        assert_eq!(date("1970-01-01").days_since_epoch, 0);
        assert_eq!(date("2026-10-16").unix_midnight(), 1_792_108_800);
        assert_eq!(
            Date::from_unix_seconds(1_792_108_800 + 86_399),
            date("2026-10-16")
        );
    }

    #[test]
    fn rejects_malformed_and_impossible_dates() {
        for bad in [
            "",
            "2026-1-01",
            "2026/01/01",
            "2026-13-01",
            "2026-00-10",
            "2026-04-31",
            "2026-02-29",
            "2026-01-00",
            "+026-01-01",
            "2026-01-01T00:00",
            "２０２６-01-01",
        ] {
            assert_eq!(bad.parse::<Date>(), Err(ParseDateError), "{bad:?}");
        }
    }

    #[test]
    fn computes_weekdays() {
        assert_eq!(date("1970-01-01").weekday(), Weekday::Thursday);
        assert_eq!(date("2026-12-09").weekday(), Weekday::Wednesday);
        assert_eq!(date("2026-03-29").weekday(), Weekday::Sunday);
    }

    #[test]
    fn finds_daylight_saving_transitions() {
        assert_eq!(last_sunday(2026, 3), date("2026-03-29"));
        assert_eq!(last_sunday(2026, 10), date("2026-10-25"));
        assert_eq!(last_sunday(2024, 3), date("2024-03-31"));
    }

    #[test]
    fn today_follows_danish_time() {
        // 2026-12-09 22:59:59 UTC is still the 9th in Copenhagen (UTC+1)...
        let winter = date("2026-12-09").unix_midnight().cast_unsigned() + 23 * 3_600;
        assert_eq!(
            Date::today_in_copenhagen(at(winter - 1)),
            date("2026-12-09")
        );
        // ...and one second later it is the 10th.
        assert_eq!(Date::today_in_copenhagen(at(winter)), date("2026-12-10"));

        // In summer (UTC+2) the day rolls over at 22:00 UTC.
        let summer = date("2026-07-01").unix_midnight().cast_unsigned() + 22 * 3_600;
        assert_eq!(
            Date::today_in_copenhagen(at(summer - 1)),
            date("2026-07-01")
        );
        assert_eq!(Date::today_in_copenhagen(at(summer)), date("2026-07-02"));
    }

    #[test]
    fn offset_switches_at_one_utc() {
        let spring = date("2026-03-29").unix_midnight() + 3_600;
        assert_eq!(copenhagen_utc_offset(spring - 1), 3_600);
        assert_eq!(copenhagen_utc_offset(spring), 7_200);
        let autumn = date("2026-10-25").unix_midnight() + 3_600;
        assert_eq!(copenhagen_utc_offset(autumn - 1), 7_200);
        assert_eq!(copenhagen_utc_offset(autumn), 3_600);
    }

    #[test]
    fn ranges_are_inclusive_and_bounded() {
        let range = DateRange::new(date("2026-12-30"), date("2027-01-02")).unwrap();
        let days: Vec<String> = range.days().map(|day| day.to_string()).collect();
        assert_eq!(
            days,
            ["2026-12-30", "2026-12-31", "2027-01-01", "2027-01-02"]
        );

        assert_eq!(
            DateRange::new(date("2026-12-02"), date("2026-12-01")),
            Err(DateRangeError::EndsBeforeStart)
        );
        assert!(DateRange::new(date("2026-12-01"), date("2026-12-31")).is_ok());
        assert_eq!(
            DateRange::new(date("2026-12-01"), date("2027-01-01")),
            Err(DateRangeError::TooLong)
        );
    }

    #[test]
    fn serialises_as_a_string() {
        let json = serde_json::to_string(&date("2026-12-09")).unwrap();
        assert_eq!(json, "\"2026-12-09\"");
        assert_eq!(
            serde_json::from_str::<Date>(&json).unwrap(),
            date("2026-12-09")
        );
        assert!(serde_json::from_str::<Date>("\"tomorrow\"").is_err());
    }
}
