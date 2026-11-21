//! The words of the "file changed on disk" question for a tab's OWN file.
//!
//! The native dialog only has Yes / No / Cancel, so the body must say what each
//! button does and why the question is asked at all: when the file changed, how
//! big it is against the editor's version, and whether git moved HEAD since the
//! editor last knew the file. Pure (the clock and the facts come in), so every
//! line is testable.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use op_editor_core::Locale;

use super::conflict::{ConflictFacts, SaveConflict};
use op_host_services::disk_fingerprint::DiskFingerprint;

/// Everything the question is built from.
pub(crate) struct OwnFileQuestion {
    pub(crate) name: String,
    pub(crate) conflict: SaveConflict,
    pub(crate) facts: ConflictFacts,
    /// Git moved HEAD in the file's repository after the editor's record.
    pub(crate) git_head_moved: bool,
    /// The name "Yes" would give the copy of the editor's version.
    pub(crate) copy_name: String,
    pub(crate) now: SystemTime,
}

pub(crate) fn own_file_body(locale: Locale, question: &OwnFileQuestion) -> String {
    let tr = |key: &'static str| op_i18n::translate(locale, key);
    let mut paragraphs: Vec<String> = Vec::new();
    let changed_at = match question.facts.disk {
        DiskFingerprint::Present { modified_nanos, .. } if modified_nanos > 0 => {
            Some(UNIX_EPOCH + Duration::from_nanos(modified_nanos.min(u64::MAX as u128) as u64))
        }
        _ => None,
    };
    let headline = match (question.conflict, changed_at) {
        (SaveConflict::ChangedOnDisk, Some(changed_at)) => tr("dialog.saveConflictOwnChangedBody")
            .replace("{{time}}", &clock_time(changed_at))
            .replace("{{ago}}", &time_ago(locale, changed_at, question.now)),
        // No usable timestamp: the unknown-state wording still names the file
        // and says what each button does.
        _ => tr("dialog.saveConflictOwnUnknownBody").to_string(),
    };
    paragraphs.push(headline.replace("{{name}}", &question.name));
    let disk_len = match question.facts.disk {
        DiskFingerprint::Present { len, .. } => Some(len),
        _ => None,
    };
    match (disk_len, question.facts.would_write_len) {
        (Some(disk), Some(mine)) => paragraphs.push(
            tr("dialog.saveConflictSizes")
                .replace("{{disk}}", &format_size(disk))
                .replace("{{mine}}", &format_size(mine)),
        ),
        (Some(disk), None) => paragraphs
            .push(tr("dialog.saveConflictDiskSize").replace("{{disk}}", &format_size(disk))),
        _ => {}
    }
    if question.git_head_moved {
        paragraphs.push(tr("dialog.saveConflictGitHint").to_string());
    }
    paragraphs.push(tr("dialog.saveConflictOwnChoices").replace("{{copy}}", &question.copy_name));
    paragraphs.join("\n\n")
}

/// `17.6 MB`, `812 KB`, `300 B` (decimal units, one decimal above 1 MB).
pub(crate) fn format_size(bytes: u64) -> String {
    if bytes >= 1_000_000 {
        format!("{:.1} MB", bytes as f64 / 1_000_000.0)
    } else if bytes >= 1_000 {
        format!("{} KB", (bytes as f64 / 1_000.0).round() as u64)
    } else {
        format!("{bytes} B")
    }
}

/// "just now", "5m ago", "3h ago", "2d ago" in the user's language (the same
/// wording the Git panel uses).
pub(crate) fn time_ago(locale: Locale, from: SystemTime, now: SystemTime) -> String {
    let seconds = now
        .duration_since(from)
        .map_or(0, |elapsed| elapsed.as_secs());
    let (key, count) = match seconds {
        0..=59 => return op_i18n::translate(locale, "git.relativeTime.justNow").to_string(),
        60..=3599 => ("git.relativeTime.minutesAgo", seconds / 60),
        3600..=86_399 => ("git.relativeTime.hoursAgo", seconds / 3600),
        _ => ("git.relativeTime.daysAgo", seconds / 86_400),
    };
    op_i18n::translate(locale, key).replace("{{count}}", &count.to_string())
}

/// `HH:MM:SS` in the local time zone (UTC where the platform gives none).
pub(crate) fn clock_time(time: SystemTime) -> String {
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
#[path = "conflict_message_tests.rs"]
mod tests;
