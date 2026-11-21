//! What a recovered document was opened FROM: the file as the editor last
//! read or wrote it, stored with each snapshot.
//!
//! A snapshot holds the edits, not the file they were made on. Without the
//! file's own state at that time, a restore can only guess from the file's
//! modification time whether the disk still holds the version the edits were
//! made on, and must treat every restored document as unverifiable (the first
//! save asks). With it the restore can PROVE the file is unchanged by comparing
//! content, and the document continues as if the app had never exited.

use std::path::Path;

use op_host_services::content_hash::ContentHash;
use op_host_services::disk_fingerprint::{DiskBaseline, DiskFingerprint};
use serde::{Deserialize, Serialize};

/// The record, in the manifest. Plain numbers and hex so the manifest stays
/// readable and every field fits JSON; a manifest written before this existed
/// has none (`Option` + `serde(default)` at the use site).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct RecoveryBase {
    pub len: u64,
    /// Nanoseconds since the Unix epoch.
    pub modified_nanos: u64,
    /// File identity on Unix; `0` where the platform has none.
    pub inode: u64,
    /// SHA-256 of the file's bytes, lowercase hex.
    pub sha256: String,
}

/// How the file on disk compares with a stored base.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BaseCheck {
    /// The same bytes the document was opened from. Carries the baseline to
    /// record for the restored document: the file as it is now, with that hash.
    Unchanged(DiskBaseline),
    /// The file holds other bytes (or is gone).
    Changed,
    /// It could not be told (unreadable, too large to hash, changing).
    Unknown,
}

impl RecoveryBase {
    /// The base a baseline describes, when it describes a real file whose
    /// content hash is known.
    pub(crate) fn from_baseline(baseline: &DiskBaseline) -> Option<Self> {
        let DiskFingerprint::Present {
            len,
            modified_nanos,
            inode,
        } = baseline.fingerprint
        else {
            return None;
        };
        Some(Self {
            len,
            modified_nanos: u64::try_from(modified_nanos).ok()?,
            inode,
            sha256: to_hex(&baseline.content?),
        })
    }

    fn fingerprint(&self) -> DiskFingerprint {
        DiskFingerprint::Present {
            len: self.len,
            modified_nanos: u128::from(self.modified_nanos),
            inode: self.inode,
        }
    }

    /// Whether `path` still holds what this base describes. The cheap
    /// fingerprint decides first; only when it differs is the file read once
    /// (stat, hash, stat: a file that changes while it is read is `Unknown`).
    pub(crate) fn check(&self, path: &Path) -> BaseCheck {
        let Some(stored) = from_hex(&self.sha256) else {
            return BaseCheck::Unknown;
        };
        let Ok(now) = DiskFingerprint::capture(path) else {
            return BaseCheck::Unknown;
        };
        if now == self.fingerprint() {
            return BaseCheck::Unchanged(DiskBaseline::new(now, Some(stored)));
        }
        if now == DiskFingerprint::Missing {
            return BaseCheck::Changed;
        }
        match crate::disk_baseline_host::hash_of_unchanged_file(Some(now), path) {
            Some(hash) if hash == stored => {
                BaseCheck::Unchanged(DiskBaseline::new(now, Some(hash)))
            }
            Some(_) => BaseCheck::Changed,
            None => BaseCheck::Unknown,
        }
    }
}

fn to_hex(hash: &ContentHash) -> String {
    hash.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn from_hex(text: &str) -> Option<ContentHash> {
    if text.len() != 64 || !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let mut hash = [0_u8; 32];
    for (index, byte) in hash.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[index * 2..index * 2 + 2], 16).ok()?;
    }
    Some(hash)
}

#[cfg(test)]
#[path = "base_tests.rs"]
mod tests;
