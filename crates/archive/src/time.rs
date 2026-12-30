//! Times in the archive are milliseconds since 1970.

use std::ops::RangeInclusive;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;

use crate::rules::trim;

/// The latest and, below zero, the earliest time that every program can show.
const LIMIT: f64 = 8.64e15;

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_millis() as i64)
}

/// The time that a value from a file stands for, whether it is a number or a date.
pub(crate) fn read_time(value: &Value) -> Option<i64> {
    let number = match value {
        Value::Number(number) => number.as_f64()?,
        Value::String(text) => {
            let text = trim(text);
            text.parse().ok().or_else(|| read_date(text))?
        }
        _ => return None,
    };
    // Versions 1 and 2 stored seconds. As milliseconds, those would all be days in early 1970.
    let time = if (1e9..1e10).contains(&number) {
        number * 1000.0
    } else {
        number
    };
    (time.abs() <= LIMIT).then_some(time.round() as i64)
}

/// Reads `2026-12-22` or `2026-12-22T21:45:00.500+01:00`. A time without an offset is UTC. Anything
/// that is not quite like that is no date, because a guess could be days off.
fn read_date(text: &str) -> Option<f64> {
    let (date, time) = text.split_once(['T', 't', ' ']).unwrap_or((text, "0"));
    let mut parts = date.split('-');
    let year = read_number(parts.next()?, 4..=4, 0..=9999)?;
    let month = read_number(parts.next()?, 1..=2, 1..=12)?;
    let first = days_since_1970(year, month, 1);
    let next = days_since_1970(year + month / 12, month % 12 + 1, 1);
    let day = read_number(parts.next()?, 1..=2, 1..=next - first)?;
    if parts.next().is_some() {
        return None;
    }

    let (time, offset) = time.split_at(time.find(['Z', 'z', '+', '-']).unwrap_or(time.len()));
    let mut parts = trim(time).split(':');
    let hours = read_number(parts.next()?, 1..=2, 0..=23)?;
    let minutes = read_number(parts.next().unwrap_or("00"), 2..=2, 0..=59)?;
    let seconds = parts.next().unwrap_or("00");
    let (whole, fraction) = seconds.split_once('.').unwrap_or((seconds, "0"));
    read_number(whole, 2..=2, 0..=59)?;
    let is_fraction = !fraction.is_empty() && fraction.bytes().all(|b| b.is_ascii_digit());
    if parts.next().is_some() || !is_fraction {
        return None;
    }
    let minutes = ((first + day - 1) * 24 + hours) * 60 + minutes - read_offset(offset)?;
    Some((minutes as f64 * 60.0 + seconds.parse::<f64>().ok()?) * 1000.0)
}

/// The minutes in `Z`, `+01:00`, `-0530`, `+01` or an empty text.
fn read_offset(text: &str) -> Option<i64> {
    let (sign, digits) = match text.split_at_checked(1) {
        None | Some(("Z" | "z", "")) => return Some(0),
        Some(("+", digits)) => (1, digits),
        Some(("-", digits)) => (-1, digits),
        _ => return None,
    };
    let (hours, minutes) = digits.split_at_checked(2)?;
    let hours = read_number(hours, 2..=2, 0..=23)?;
    let minutes = match minutes {
        "" => 0,
        minutes => read_number(minutes.strip_prefix(':').unwrap_or(minutes), 2..=2, 0..=59)?,
    };
    Some(sign * (hours * 60 + minutes))
}

/// Unlike `parse`, this takes no signs, and only so many digits.
fn read_number(
    text: &str,
    digits: RangeInclusive<usize>,
    valid: RangeInclusive<i64>,
) -> Option<i64> {
    let is_number = digits.contains(&text.len()) && text.bytes().all(|b| b.is_ascii_digit());
    let number = is_number.then(|| text.parse().ok())??;
    valid.contains(&number).then_some(number)
}

/// Counts in years that start in March, so that a leap day is the last day of its year.
fn days_since_1970(year: i64, month: i64, day: i64) -> i64 {
    let year = if month < 3 { year - 1 } else { year };
    let leap_days = year.div_euclid(4) - year.div_euclid(100) + year.div_euclid(400);
    let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    year * 365 + leap_days + day_of_year - 719_468
}
