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

/// `YYYY-MM-DD HH:MM:SS` in the local time zone (UTC where the platform gives
/// none): the stamp of a log line that must stay readable across days.
pub fn local_date_time(time: SystemTime) -> String {
    let seconds = time
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    #[cfg(unix)]
    {
        let raw = seconds as libc::time_t;
        // SAFETY: same contract as in `clock_time`.
        let mut broken_down: libc::tm = unsafe { std::mem::zeroed() };
        let converted = unsafe { libc::localtime_r(&raw, &mut broken_down) };
        if !converted.is_null() {
            return format!(
                "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
                broken_down.tm_year + 1900,
                broken_down.tm_mon + 1,
                broken_down.tm_mday,
                broken_down.tm_hour,
                broken_down.tm_min,
                broken_down.tm_sec
            );
        }
    }
    // Days since the epoch to a civil date (Howard Hinnant's algorithm).
    let days = (seconds / 86_400) as i64 + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02} {}", clock_time(time))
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

    #[test]
    fn a_log_stamp_is_a_date_then_a_time_of_day() {
        let stamp = local_date_time(SystemTime::now());
        let (date, time) = stamp.split_once(' ').expect("date and time");
        assert_eq!(date.split('-').count(), 3, "{stamp}");
        assert_eq!(time.split(':').count(), 3, "{stamp}");
    }
}
