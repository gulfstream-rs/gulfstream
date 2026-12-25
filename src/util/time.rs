//! Timestamps are stored as fixed-width RFC 3339 UTC text so that SQLite can
//! compare and sort them lexicographically.

use jiff::{SignedDuration, Span, Timestamp, civil::Date, tz::TimeZone};

use crate::error::AppError;

/// Current time in the storage format.
#[must_use]
pub fn now_text() -> String {
    format_timestamp(Timestamp::now())
}

/// Formats a timestamp with a fixed number of fractional digits.
#[must_use]
pub fn format_timestamp(timestamp: Timestamp) -> String {
    format!("{timestamp:.3}")
}

/// Parses a stored timestamp.
pub fn parse_timestamp(value: &str) -> Result<Timestamp, AppError> {
    value.parse::<Timestamp>().map_err(AppError::internal)
}

/// Shifts a timestamp by whole seconds, saturating at the supported range.
#[must_use]
pub fn shift_seconds(timestamp: Timestamp, seconds: i64) -> Timestamp {
    timestamp
        .saturating_add(SignedDuration::from_secs(seconds))
        .unwrap_or(timestamp)
}

/// Current UTC calendar day.
#[must_use]
pub fn today() -> Date {
    day_of(Timestamp::now())
}

/// UTC calendar day of a timestamp.
#[must_use]
pub fn day_of(timestamp: Timestamp) -> Date {
    TimeZone::UTC.to_datetime(timestamp).date()
}

/// Shifts a date by whole days, or `None` outside the supported calendar.
#[must_use]
pub fn shift_days(date: Date, days: i64) -> Option<Date> {
    date.checked_add(Span::new().try_days(days).ok()?).ok()
}

/// Whole days from `from` to `to` (negative when `to` is earlier).
#[must_use]
pub fn days_between(from: Date, to: Date) -> i64 {
    to.duration_since(from).as_hours() / 24
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;

    #[test]
    fn stored_timestamps_sort_lexicographically() {
        let whole: Timestamp = "2026-01-02T03:04:05Z".parse().expect("timestamp");
        let fraction: Timestamp = "2026-01-02T03:04:05.5Z".parse().expect("timestamp");
        assert_eq!(format_timestamp(whole), "2026-01-02T03:04:05.000Z");
        assert!(format_timestamp(whole) < format_timestamp(fraction));
        assert_eq!(
            parse_timestamp(&format_timestamp(fraction)).expect("round trip"),
            fraction
        );
    }

    #[test]
    fn calendar_helpers_are_checked() {
        assert_eq!(shift_days(date(2026, 3, 1), -1), Some(date(2026, 2, 28)));
        assert_eq!(shift_days(Date::MIN, -1), None);
        assert_eq!(days_between(date(2026, 1, 1), date(2026, 2, 1)), 31);
        assert_eq!(days_between(date(2026, 2, 1), date(2026, 1, 1)), -31);
    }
}
