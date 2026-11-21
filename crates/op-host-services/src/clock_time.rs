//! A wall-clock time of day for messages a person reads.

use std::time::{SystemTime, UNIX_EPOCH};

/// `HH:MM:SS` in the local time zone (UTC where the platform gives none).
pub fn clock_time(time: SystemTime) -> String {
    let seconds = time
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    #[cfg(unix)]
    {
        let raw = seconds as libc::time_t;
        // SAFETY: `localtime_r` writes only into the zeroed `tm` we own and
        // reads `raw`; both outlive the call.
        let mut broken_down: libc::tm = unsafe { std::mem::zeroed() };
        let converted = unsafe { libc::localtime_r(&raw, &mut broken_down) };
        if !converted.is_null() {
            return format!(
                "{:02}:{:02}:{:02}",
                broken_down.tm_hour, broken_down.tm_min, broken_down.tm_sec
            );
        }
    }
    format!(
        "{:02}:{:02}:{:02}",
        (seconds / 3600) % 24,
        (seconds / 60) % 60,
        seconds % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_of_day_has_three_two_digit_fields() {
        let text = clock_time(SystemTime::now());
        let fields: Vec<&str> = text.split(':').collect();
        assert_eq!(fields.len(), 3, "{text}");
        assert!(fields.iter().all(|field| field.len() == 2), "{text}");
    }
}
