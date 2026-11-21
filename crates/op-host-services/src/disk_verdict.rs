//! Is a file different from what the editor remembers, in any way that matters?
//!
//! The fingerprint (size + mtime + inode) changes when a `git checkout` or
//! `merge` rewrites a file with the very same bytes, so on its own it cries
//! wolf. [`judge`] stats the file and, ONLY when the fingerprint differs,
//! reads it once (capped at [`MAX_HASHED_BYTES`]) and compares its hash with
//! the hash of the bytes the editor last read or wrote, and with the bytes it is
//! about to write.

use std::path::Path;

use crate::content_hash::{hash_file, ContentHash, WriteProbe, MAX_HASHED_BYTES};
use crate::disk_fingerprint::{DiskBaseline, DiskFingerprint};

/// What the disk holds when the fingerprint differs and the content could not
/// be matched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChangedFacts {
    /// The file as observed now.
    pub current: DiskFingerprint,
    /// Length of the bytes the editor would write, when it had to work them out.
    pub would_write_len: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiskVerdict {
    /// The fingerprint matches.
    Unchanged,
    /// The file was touched or rewritten with the same bytes: not a change.
    /// Carries the baseline to keep from now on (new fingerprint, same hash).
    Touched(DiskBaseline),
    /// The file differs from the baseline but already holds exactly what is
    /// about to be written: writing is a no-op.
    WouldWriteSame,
    /// A real change, or the editor cannot prove otherwise (no hash recorded,
    /// file too large to hash, unreadable content, a `Stale` / `Missing` record).
    Changed(ChangedFacts),
    /// The file is gone.
    Missing,
    /// The file could not be examined.
    Unreadable(String),
}

/// Judge `path` against `baseline`. `would_write` is asked at most once, and
/// only when the content hash of the baseline cannot decide.
pub fn judge(
    baseline: &DiskBaseline,
    path: &Path,
    would_write: impl FnOnce() -> Option<WriteProbe>,
) -> DiskVerdict {
    match DiskFingerprint::capture(path) {
        Ok(current) => judge_observed(baseline, current, path, would_write),
        Err(error) => DiskVerdict::Unreadable(error.to_string()),
    }
}

/// [`judge`] for a fingerprint the caller already took (it must have been taken
/// BEFORE any read of the file, so a later change still reads as one).
pub fn judge_observed(
    baseline: &DiskBaseline,
    current: DiskFingerprint,
    path: &Path,
    would_write: impl FnOnce() -> Option<WriteProbe>,
) -> DiskVerdict {
    if current == baseline.fingerprint {
        return DiskVerdict::Unchanged;
    }
    let DiskFingerprint::Present { len, .. } = current else {
        return DiskVerdict::Missing;
    };
    let changed = |would_write_len| {
        DiskVerdict::Changed(ChangedFacts {
            current,
            would_write_len,
        })
    };
    // Only a record of a real file can be matched by content.
    let DiskFingerprint::Present {
        len: baseline_len, ..
    } = baseline.fingerprint
    else {
        return changed(None);
    };
    if len > MAX_HASHED_BYTES {
        return changed(None);
    }
    let mut disk_hash: Option<Option<ContentHash>> = None;
    let mut hash_of_disk = || *disk_hash.get_or_insert_with(|| hash_file(path).ok());
    if let Some(known) = baseline.content {
        // A different length can never be the same bytes: skip the read.
        if baseline_len == len && hash_of_disk() == Some(known) {
            return DiskVerdict::Touched(DiskBaseline::new(current, Some(known)));
        }
    }
    let probe = would_write();
    if let Some(probe) = probe {
        if probe.len == len && hash_of_disk() == Some(probe.hash) {
            return DiskVerdict::WouldWriteSame;
        }
    }
    changed(probe.map(|probe| probe.len))
}

#[cfg(test)]
#[path = "disk_verdict_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "disk_verdict_git_tests.rs"]
mod git_tests;
