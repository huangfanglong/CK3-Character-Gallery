//! The limits of a recording.

use std::time::Duration;

/// The width and height of every portrait in pixels.
pub const PORTRAIT_SIZE: u32 = 450;
pub const FRAMES_PER_SECOND: u32 = 30;
pub const MAX_DURATION: Duration = Duration::from_secs(25);
pub const MAX_FRAMES: u32 = FRAMES_PER_SECOND * MAX_DURATION.as_secs() as u32;
pub const MAX_VIDEO_BYTES: usize = 75 * 1024 * 1024;
pub const LOOP_SEARCH_SECONDS_DEFAULT: u32 = 2;
pub const LOOP_SEARCH_SECONDS_MAX: u32 = MAX_DURATION.as_secs() as u32;

/// The seconds a loop search may take, from a saved or typed number of any kind.
pub fn loop_search_seconds(value: f64) -> u32 {
    if value.is_finite() && value >= 1.0 {
        value.min(LOOP_SEARCH_SECONDS_MAX.into()) as u32
    } else {
        LOOP_SEARCH_SECONDS_DEFAULT
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recording_has_fixed_limits() {
        assert_eq!(MAX_FRAMES, 750);
        assert_eq!(LOOP_SEARCH_SECONDS_MAX, 25);
    }

    #[test]
    fn loop_search_seconds_are_whole_and_limited() {
        for (value, expected) in [
            (10.0, 10),
            (25.0, 25),
            (26.0, 25),
            (9999.0, 25),
            (3.8, 3),
            (0.0, 2),
            (0.9, 2),
            (-1.0, 2),
            (f64::NAN, 2),
            (f64::INFINITY, 2),
        ] {
            assert_eq!(loop_search_seconds(value), expected, "{value}");
        }
    }
}
