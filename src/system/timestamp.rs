//! RFC 3339 UTC instants, written by hand instead of pulled from a crate.
//!
//! `chrono` is unmaintained as of RUSTSEC-2026-0543, with no patched version to
//! move to, and this repository only ever needed four things from a date
//! library: stamp an install, read that stamp back, print it the same way every
//! time, and compare two of them. That is a calendar conversion and a format
//! string, not four hundred kilobytes of dependency.
//!
//! Storing a value as the string that gets written to disk would be simpler and
//! would order wrongly: `2026-12-21T00:00:00Z` sorts after
//! `2026-12-21T00:00:00.5Z` because `Z` is greater than `.`, so two records
//! written a moment apart compare backwards. This type parses once on the way
//! in, keeps the instant as numbers, and renders the one canonical spelling on
//! the way out, which makes ordering agree with the clock.
//!
//! The wire format is unchanged from what `chrono`'s serde support wrote, so
//! every registry written by 0.11.1 and earlier still loads.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;
use std::str::FromStr;
use std::time::{SystemTime, UNIX_EPOCH};

/// Seconds in a day, and the epoch of the civil calendar used by RFC 3339.
const SECS_PER_DAY: i64 = 86_400;
/// Nanoseconds per second, the unit the fractional part counts.
const NANOS_PER_SEC: u32 = 1_000_000_000;

/// A point in time, to the nanosecond, always in UTC.
///
/// Ordered by the instant it holds, not by its text, so a registry sorted with
/// this type lists installs in the order they happened.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Timestamp {
    /// Seconds since 1970-01-01T00:00:00Z. Negative before the epoch, which no
    /// install stamp should be, but a file can carry any modification time.
    secs: i64,
    /// Nanoseconds within that second, always below one second.
    nanos: u32,
}

/// Why a string is not an RFC 3339 UTC instant.
///
/// The message names the offending part, because the only way to hit this is a
/// hand edited registry or a record written by something that is not cudamgr,
/// and the person holding that file needs to know which field to fix.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimestampError {
    input: String,
    reason: &'static str,
}

impl fmt::Display for TimestampError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "not an RFC 3339 UTC timestamp, {}: {:?}",
            self.reason, self.input
        )
    }
}

impl std::error::Error for TimestampError {}

impl TimestampError {
    fn new(input: &str, reason: &'static str) -> Self {
        Self {
            input: input.to_string(),
            reason,
        }
    }
}

impl Timestamp {
    /// Now, from the system clock.
    pub fn now() -> Self {
        Self::from_system_time(SystemTime::now())
    }

    /// A timestamp for a filesystem time, the way install dates are recovered
    /// from a directory's creation time.
    ///
    /// A time before 1970, which only a broken clock or a badly set file can
    /// produce, is reported as the epoch. That renders as 1970 rather than as a
    /// plausible looking date, so a wrong value looks wrong instead of hiding.
    pub fn from_system_time(time: SystemTime) -> Self {
        let Ok(after) = time.duration_since(UNIX_EPOCH) else {
            // Before the epoch. A file cannot legitimately carry that date, so the
            // epoch is reported rather than a date that looks real.
            return Self::default();
        };
        Self {
            secs: after.as_secs() as i64,
            nanos: after.subsec_nanos(),
        }
    }

    /// Seconds since the Unix epoch.
    pub fn as_secs(&self) -> i64 {
        self.secs
    }

    /// The whole second count and the fraction, for callers that need the parts
    /// rather than the text.
    pub fn parts(&self) -> (i64, u32) {
        (self.secs, self.nanos)
    }
}

impl Default for Timestamp {
    /// The epoch. Used where a struct needs a value and none is known yet.
    fn default() -> Self {
        Self { secs: 0, nanos: 0 }
    }
}

impl fmt::Display for Timestamp {
    /// `YYYY-MM-DDTHH:MM:SS.nnnnnnnnnZ`.
    ///
    /// The fraction is always nine digits. Trimming trailing zeros would be
    /// shorter and would make the text sort differently from the instant again,
    /// which is the bug this type exists to avoid.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let days = self.secs.div_euclid(SECS_PER_DAY);
        let in_day = self.secs.rem_euclid(SECS_PER_DAY);
        let (year, month, day) = civil_from_days(days);
        let hour = in_day / 3600;
        let minute = (in_day % 3600) / 60;
        let second = in_day % 60;
        write!(
            f,
            "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{:09}Z",
            self.nanos
        )
    }
}

impl FromStr for Timestamp {
    type Err = TimestampError;

    /// Parses `YYYY-MM-DDTHH:MM:SS` with an optional `.fraction` and a `Z` or
    /// `+00:00` zone.
    ///
    /// A non zero offset is refused rather than converted. Every value here is
    /// written by this crate in UTC, so an offset means the file came from
    /// somewhere else and quietly shifting it would hide that.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let bytes = text.as_bytes();
        if bytes.len() < 20 {
            return Err(TimestampError::new(
                text,
                "too short to hold a date and a time",
            ));
        }
        if bytes[4] != b'-' || bytes[7] != b'-' {
            return Err(TimestampError::new(text, "the date is not YYYY-MM-DD"));
        }
        if bytes[10] != b'T' && bytes[10] != b't' {
            return Err(TimestampError::new(
                text,
                "the date and time are not split by T",
            ));
        }
        if bytes[13] != b':' || bytes[16] != b':' {
            return Err(TimestampError::new(text, "the time is not HH:MM:SS"));
        }

        let year = i64::from(digits(text, 0, 4)?);
        let month: u32 = digits(text, 5, 2)?;
        let day: u32 = digits(text, 8, 2)?;
        let hour: u32 = digits(text, 11, 2)?;
        let minute: u32 = digits(text, 14, 2)?;
        let second: u32 = digits(text, 17, 2)?;

        if !(1..=12).contains(&month) {
            return Err(TimestampError::new(text, "the month is not 1 to 12"));
        }
        if day == 0 || day > days_in_month(year, month) {
            return Err(TimestampError::new(
                text,
                "the day does not exist in that month",
            ));
        }
        if hour > 23 {
            return Err(TimestampError::new(text, "the hour is not 0 to 23"));
        }
        if minute > 59 {
            return Err(TimestampError::new(text, "the minute is not 0 to 59"));
        }
        // 60 is a leap second, which RFC 3339 allows and this crate never writes.
        // Refusing it keeps one spelling per instant, which is what ordering needs.
        if second > 59 {
            return Err(TimestampError::new(text, "the second is not 0 to 59"));
        }

        let mut rest = 19;
        let mut nanos: u32 = 0;
        if bytes.get(rest) == Some(&b'.') {
            rest += 1;
            let start = rest;
            while bytes.get(rest).is_some_and(u8::is_ascii_digit) {
                rest += 1;
            }
            let written = rest - start;
            if written == 0 {
                return Err(TimestampError::new(
                    text,
                    "a decimal point with no digits after it",
                ));
            }
            if written > 9 {
                return Err(TimestampError::new(
                    text,
                    "more than nine digits of a second",
                ));
            }
            // "1" means a tenth, so the fraction is scaled, not padded blindly.
            let value: u32 = digits(text, start, written)?;
            nanos = value * (NANOS_PER_SEC / 10u32.pow(written as u32));
        }

        let zone = &text[rest..];
        let names_utc = matches!(zone, "Z" | "z" | "+00:00" | "+0000" | "-00:00" | "-0000");
        if !names_utc {
            return Err(TimestampError::new(
                text,
                "the zone is not Z, the only one written",
            ));
        }

        let secs = days_from_civil(year, month, day) * SECS_PER_DAY
            + i64::from(hour) * 3600
            + i64::from(minute) * 60
            + i64::from(second);

        Ok(Self { secs, nanos })
    }
}

/// Reads `len` ASCII digits at `at` as a number, without a slice panic.
fn digits(text: &str, at: usize, len: usize) -> Result<u32, TimestampError> {
    let slice = text
        .get(at..at + len)
        .ok_or_else(|| TimestampError::new(text, "the field is cut short"))?;
    if !slice.bytes().all(|b| b.is_ascii_digit()) {
        return Err(TimestampError::new(
            text,
            "a field holds something other than digits",
        ));
    }
    slice
        .parse::<u32>()
        .map_err(|_| TimestampError::new(text, "a field does not fit in a number"))
}

/// Whether `year` is a leap year in the Gregorian calendar, which is the calendar
/// RFC 3339 dates are in.
fn is_leap_year(year: i64) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

/// The last day of `month`, so 31 February is refused instead of rolled over.
fn days_in_month(year: i64, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap_year(year) => 29,
        2 => 28,
        _ => 0,
    }
}

/// Days since 1970-01-01 for a civil date, from Howard Hinnant's `days_from_civil`.
///
/// It works by shifting the year to start in March, which puts the leap day at
/// the end of a 400 year cycle and makes the arithmetic exact in integer maths.
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = (year - era * 400) as u64;
    let month_prime = if month > 2 { month - 3 } else { month + 9 } as u64;
    let day_of_year = (153 * month_prime + 2) / 5 + u64::from(day) - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era as i64 - 719_468
}

/// The civil date for a day count since 1970-01-01, the inverse of
/// [`days_from_civil`].
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let days = days + 719_468;
    let era = if days >= 0 { days } else { days - 146_096 } / 146_097;
    let day_of_era = (days - era * 146_097) as u64;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era as i64 + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * month_prime + 2) / 5 + 1) as u32;
    let month = if month_prime < 10 {
        month_prime + 3
    } else {
        month_prime - 9
    } as u32;
    (if month <= 2 { year + 1 } else { year }, month, day)
}

impl Serialize for Timestamp {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Timestamp {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor;

        impl serde::de::Visitor<'_> for Visitor {
            type Value = Timestamp;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("an RFC 3339 UTC timestamp such as 2026-12-22T10:00:00.000000000Z")
            }

            fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<Timestamp, E> {
                Timestamp::from_str(value).map_err(E::custom)
            }
        }

        deserializer.deserialize_str(Visitor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every shape a real record has carried. The first two are what 0.11.1 and
    /// earlier wrote through chrono, the third is the fixture spelling in
    /// `registry.rs` tests, so all three have to keep loading.
    #[test]
    fn reads_the_spellings_already_on_disk() {
        for text in [
            "2026-12-19T17:12:43.499014140Z",
            "2026-12-19T17:13:23.449845983Z",
            "2026-12-21T00:00:00Z",
            "2026-12-21T00:00:00.5Z",
            "1970-01-01T00:00:00Z",
        ] {
            let parsed = Timestamp::from_str(text)
                .unwrap_or_else(|e| panic!("a record on disk must load, {e}"));
            // The instantaneous value must survive, the spelling need not.
            assert!(parsed.to_string().ends_with('Z'), "{text} lost its zone");
        }
    }

    /// The round trip is what makes the registry rewrite safe: a value read from
    /// disk and written back has to be the same instant.
    #[test]
    fn a_rendered_value_parses_back_to_the_same_instant() {
        let original = Timestamp {
            secs: 1_800_000_000,
            nanos: 123_456_789,
        };
        let text = original.to_string();
        assert_eq!(text, "2027-01-15T08:00:00.123456789Z");
        assert_eq!(Timestamp::from_str(&text).unwrap(), original);
    }

    /// The bug that a string representation would have. `Z` sorts above `.`, so a
    /// whole second would compare after a fractional one a moment later.
    #[test]
    fn ordering_follows_the_clock_not_the_text() {
        let whole = Timestamp::from_str("2026-12-21T00:00:00Z").unwrap();
        let half = Timestamp::from_str("2026-12-21T00:00:00.5Z").unwrap();
        assert!(
            whole < half,
            "a whole second must precede the half after it"
        );
        assert!(
            "2026-12-21T00:00:00Z" > "2026-12-21T00:00:00.5Z",
            "the text really does sort the wrong way round, which is why this type exists"
        );

        let mut stamps = vec![whole, half];
        stamps.sort();
        assert_eq!(stamps, vec![whole, half]);
    }

    /// A leap day has to parse, and the day after a non leap February has to be
    /// March rather than a 29th that does not exist.
    #[test]
    fn the_calendar_knows_its_leap_years() {
        assert!(Timestamp::from_str("2024-02-29T00:00:00Z").is_ok());
        assert!(Timestamp::from_str("2026-02-29T00:00:00Z").is_err());
        assert!(Timestamp::from_str("2000-02-29T00:00:00Z").is_ok());
        // 1900 is divisible by four and not a leap year, the case a naive rule gets
        // wrong.
        assert!(Timestamp::from_str("1900-02-29T00:00:00Z").is_err());
        assert!(Timestamp::from_str("2026-04-31T00:00:00Z").is_err());
        assert!(Timestamp::from_str("2026-13-01T00:00:00Z").is_err());
    }

    /// Round trip a wide span of days through both conversions. A single cycle of
    /// the 400 year calendar would catch most errors, and this walks across the
    /// epoch as well, where a truncating division would break.
    #[test]
    fn day_conversions_are_inverses_across_four_centuries() {
        for days in (-100_000..100_000).step_by(7) {
            let (year, month, day) = civil_from_days(days);
            assert_eq!(
                days_from_civil(year, month, day),
                days,
                "{days} came back as {year}-{month}-{day}"
            );
        }
    }

    /// A clock before the epoch is a broken clock, and it must not render as a
    /// plausible install date.
    #[test]
    fn a_pre_epoch_time_reports_the_epoch() {
        let before = UNIX_EPOCH - std::time::Duration::from_secs(60);
        let stamped = Timestamp::from_system_time(before);
        assert_eq!(stamped, Timestamp::default());
    }

    #[test]
    fn a_fraction_is_scaled_not_padded() {
        let tenth = Timestamp::from_str("2026-12-21T00:00:00.1Z").unwrap();
        assert_eq!(tenth.nanos, 100_000_000);
        let full = Timestamp::from_str("2026-12-21T00:00:00.000000001Z").unwrap();
        assert_eq!(full.nanos, 1);
    }

    #[test]
    fn a_bad_field_names_what_is_wrong() {
        for (text, expected) in [
            ("2026-12-21", "too short"),
            ("2026/12/21T00:00:00Z", "not YYYY-MM-DD"),
            ("2026-12-21 00:00:00Z", "not split by T"),
            ("2026-12-21T00:00:00+05:30", "the zone is not Z"),
            ("2026-12-21T00:00:00.Z", "no digits"),
            ("2026-12-21T00:00:00.1234567890Z", "more than nine"),
            ("2026-12-21T24:00:00Z", "0 to 23"),
            ("2026-12-21T00:60:00Z", "0 to 59"),
            ("2026-12-21T00:00:60Z", "0 to 59"),
            ("2026-ab-21T00:00:00Z", "other than digits"),
        ] {
            match Timestamp::from_str(text) {
                Ok(parsed) => panic!("{text} was accepted as {parsed}"),
                Err(e) => assert!(
                    e.to_string().contains(expected),
                    "{text} reported {e}, wanted {expected}"
                ),
            }
        }
    }

    /// A hand edited registry is the only way an invalid value reaches serde, and
    /// the error has to say which value was wrong rather than "invalid type".
    /// A null stamp is refused too, because a defaulted install date is a wrong
    /// date while a refused file is a bug report.
    #[test]
    fn a_hand_edited_stamp_is_refused_and_the_value_is_named() {
        #[derive(Debug, serde::Deserialize)]
        struct Record {
            install_date: Timestamp,
        }

        // The good case first, so the refusals below are proven against a struct
        // that can in fact load.
        let good: Record = serde_json::from_str(r#"{"install_date": "2026-12-21T00:00:00Z"}"#)
            .expect("a stamp in the documented format must load");
        assert_eq!(
            good.install_date,
            Timestamp::from_str("2026-12-21T00:00:00Z").unwrap()
        );

        let error = serde_json::from_str::<Record>(r#"{"install_date": "yesterday"}"#)
            .expect_err("a non timestamp must not load");
        assert!(
            error.to_string().contains("yesterday"),
            "the message must quote the value: {error}"
        );

        assert!(
            serde_json::from_str::<Record>(r#"{"install_date": null}"#).is_err(),
            "a null install date must be refused rather than defaulted"
        );
    }

    #[test]
    fn a_serialised_stamp_is_a_json_string() {
        #[derive(serde::Serialize)]
        struct Record {
            install_date: Timestamp,
        }

        let json = serde_json::to_string(&Record {
            install_date: Timestamp::from_str("2026-12-21T00:00:00Z").unwrap(),
        })
        .expect("serialising a stamp cannot fail");
        assert_eq!(json, r#"{"install_date":"2026-12-21T00:00:00.000000000Z"}"#);
    }
}
