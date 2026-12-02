//! A tiny append-only log: one line per hook call.
//!
//! Hooks run where nobody is looking, so this file is how you find out
//! whether a hook fired and what yourturn did about it.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::paths;

/// Keep the log from growing forever.
const MAX_BYTES: u64 = 256 * 1024;

pub fn write(message: &str) {
    // Logging must never break a hook, so every error here is ignored.
    let path = paths::log_file();
    let _ = fs::create_dir_all(paths::base_dir());

    if fs::metadata(&path).is_ok_and(|meta| meta.len() > MAX_BYTES) {
        let _ = fs::rename(&path, path.with_extension("log.old"));
    }

    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&path) {
        // One write per line, so lines from several processes do not mix.
        // Some error messages span several lines; keep each entry on one.
        let message = message.split_whitespace().collect::<Vec<_>>().join(" ");
        let line = format!("{} {message}\n", timestamp());
        let _ = file.write_all(line.as_bytes());
    }
}

/// The current time as `2026-12-02T09:15:42Z`.
fn timestamp() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    let (hour, minute, second) = ((secs / 3600) % 24, (secs / 60) % 60, secs % 60);
    let (year, month, day) = date_from_days(secs / 86_400);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

/// Days since 1970-01-01 to (year, month, day).
/// This is Howard Hinnant's well-known "civil from days" algorithm.
fn date_from_days(days: u64) -> (u64, u64, u64) {
    let z = days + 719_468;
    let era = z / 146_097;
    let day_of_era = z % 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let mp = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = year_of_era + era * 400 + if month <= 2 { 1 } else { 0 };
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use super::date_from_days;

    #[test]
    fn known_dates() {
        assert_eq!(date_from_days(0), (1970, 1, 1));
        assert_eq!(date_from_days(19_782), (2024, 2, 29));
        assert_eq!(date_from_days(20_789), (2026, 12, 2));
    }
}
