//! Times in the archive are milliseconds since 1970.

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

/// Reads `2026-12-22` or `2026-12-22T21:45:00.500+01:00`. A time without an offset is UTC.
fn read_date(text: &str) -> Option<f64> {
    let (date, time) = text.split_once(['T', 't', ' ']).unwrap_or((text, "0"));
    let mut parts = date.split('-').map(|part| part.parse::<i64>().ok());
    let (year, month, day) = (parts.next()??, parts.next()??, parts.next()??);
    if parts.next().is_some()
        || !(0..=9999).contains(&year)
        || !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
    {
        return None;
    }

    let (time, offset) = time.split_at(time.find(['Z', 'z', '+', '-']).unwrap_or(time.len()));
    let mut seconds = (days_since_1970(year, month, day) * 86_400) as f64 - read_offset(offset)?;
    let mut parts = time.split(':');
    for unit in [3600.0, 60.0, 1.0] {
        if let Some(part) = parts.next() {
            seconds += trim(part).parse::<f64>().ok()? * unit;
        }
    }
    parts.next().is_none().then_some(seconds * 1000.0)
}

/// The seconds in `Z`, `+01:00`, `-0530` or an empty text.
fn read_offset(text: &str) -> Option<f64> {
    let digits = text.replace(['Z', 'z', '+', '-', ':'], "");
    if digits.is_empty() {
        return Some(0.0);
    }
    let hours: f64 = digits.get(..2)?.parse().ok()?;
    let minutes: f64 = digits
        .get(2..)
        .filter(|rest| !rest.is_empty())
        .map_or(Ok(0.0), str::parse)
        .ok()?;
    let seconds = hours * 3600.0 + minutes * 60.0;
    Some(if text.starts_with('-') {
        -seconds
    } else {
        seconds
    })
}

/// Counts in years that start in March, so that a leap day is the last day of its year.
fn days_since_1970(year: i64, month: i64, day: i64) -> i64 {
    let year = if month < 3 { year - 1 } else { year };
    let leap_days = year.div_euclid(4) - year.div_euclid(100) + year.div_euclid(400);
    let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    year * 365 + leap_days + day_of_year - 719_468
}
