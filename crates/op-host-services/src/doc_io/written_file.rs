//! What a writer left at its destination, observed AT the rename.
//!
//! The editor remembers each file it wrote (`DiskBaseline`) and refuses to
//! overwrite it later when the disk no longer matches. If that record were read
//! back from the destination some time after the rename, a third party's write
//! landing in between would be swallowed into the record and the next conflict
//! would go unseen. So the record is built from two observations taken inside
//! the commit itself:
//!
//! * the temporary file's own metadata (`File::metadata` on the open handle),
//!   read after the last byte is written and before the rename; and
//! * a `stat` of the destination in the very next call after the rename.
//!
//! A rename keeps the inode and the modification time, so when the two agree
//! the destination IS the file that was just written. When they differ either
//! somebody else replaced the file in that instant or the platform reports a
//! renamed file differently (Windows `ReplaceFileW`); the destination's bytes
//! then decide: the written bytes still there = fine, anything else = the
//! returned fingerprint is [`DiskFingerprint::Stale`], so the next save asks.
//!
//! Remaining race: a write that keeps the inode, the length and the
//! modification time of the file just renamed (only possible on a filesystem
//! with coarse timestamps) and lands between the rename and the `stat`.

use std::fs::File;
use std::path::Path;

use super::{remove_stale_sidecar, DocIoError};
use crate::content_hash::{hash_file, ContentHash, MAX_HASHED_BYTES};
use crate::disk_fingerprint::{DiskBaseline, DiskFingerprint};

/// A file a writer just published, as it stands at its destination.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WrittenFile {
    /// SHA-256 of the bytes written.
    pub hash: ContentHash,
    /// Number of bytes written.
    pub len: u64,
    /// The destination right after the rename; [`DiskFingerprint::Stale`] when
    /// it is not provably the file that was written.
    pub fingerprint: DiskFingerprint,
}

impl WrittenFile {
    /// The record the next check of this file is made against.
    pub fn baseline(&self) -> DiskBaseline {
        DiskBaseline::new(self.fingerprint, Some(self.hash))
    }
}

/// A fully written temporary file that is about to be renamed into place.
pub(super) struct StagedFile {
    fingerprint: Option<DiskFingerprint>,
    hash: ContentHash,
    len: u64,
}

impl StagedFile {
    /// Take the temp file's own metadata. `file` must be the open handle the
    /// bytes went through, with everything flushed into it.
    pub(super) fn of(file: &File, hash: ContentHash, len: u64) -> Self {
        Self {
            fingerprint: file
                .metadata()
                .ok()
                .map(|m| DiskFingerprint::from_metadata(&m)),
            hash,
            len,
        }
    }
}

/// Rename `tmp` over `path` (keeping the previous bytes as a version first)
/// and report what the destination holds.
pub(super) fn commit_staged_observed(
    tmp: &Path,
    path: &Path,
    staged: &StagedFile,
) -> Result<WrittenFile, DocIoError> {
    super::version_backup::backup_before_replace(path);
    super::atomic_file::replace_file(tmp, path)?;
    #[cfg(test)]
    after_rename_hook::run(path);
    // The very next call after the rename: nothing else may sit in between.
    let observed = DiskFingerprint::capture(path);
    let fingerprint = vouched(staged, observed, path);
    // So a burst of automatic writes can tell its own bytes from somebody
    // else's (see `version_backup`); never from a file that is not ours.
    if fingerprint != DiskFingerprint::Stale {
        super::version_backup::note_own_write(path, fingerprint);
    }
    remove_stale_sidecar(path);
    Ok(WrittenFile {
        hash: staged.hash,
        len: staged.len,
        fingerprint,
    })
}

fn vouched(
    staged: &StagedFile,
    observed: std::io::Result<DiskFingerprint>,
    path: &Path,
) -> DiskFingerprint {
    let Ok(observed @ DiskFingerprint::Present { len, .. }) = observed else {
        return DiskFingerprint::Stale;
    };
    if staged.fingerprint == Some(observed) {
        return observed;
    }
    let same_bytes = len == staged.len
        && len <= MAX_HASHED_BYTES
        && hash_file(path).is_ok_and(|hash| hash == staged.hash);
    if same_bytes {
        observed
    } else {
        DiskFingerprint::Stale
    }
}

/// Test seam: run code between the rename and the observation, as a third
/// party's write would. Keyed by destination path, so it works from any thread.
#[cfg(test)]
pub(crate) mod after_rename_hook {
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;

    type Hook = Box<dyn FnOnce(&Path) + Send>;
    static HOOKS: Mutex<Vec<(PathBuf, Hook)>> = Mutex::new(Vec::new());

    pub(crate) fn install(path: &Path, hook: impl FnOnce(&Path) + Send + 'static) {
        HOOKS
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .push((path.to_path_buf(), Box::new(hook)));
    }

    pub(super) fn run(path: &Path) {
        let hook = {
            let mut hooks = HOOKS.lock().unwrap_or_else(|poison| poison.into_inner());
            hooks
                .iter()
                .position(|(target, _)| target == path)
                .map(|index| hooks.remove(index).1)
        };
        if let Some(hook) = hook {
            hook(path);
        }
    }
}

#[cfg(test)]
#[path = "written_file_tests.rs"]
mod tests;
