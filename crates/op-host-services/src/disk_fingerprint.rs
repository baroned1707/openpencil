//! What a file looked like on disk when the editor last read or wrote it.
//!
//! A document saved "in place" by an agent (or by autosave) must never replace
//! a file somebody else changed since the editor opened it. The editor
//! remembers a [`DiskFingerprint`] of each open document's file and compares it
//! with the file's current one right before a write. Size + modification time
//! (+ inode on Unix, which an external editor's rename-over changes even when
//! the other two match) is cheap; hashing a large `.op` on every save is not.
//! So the hash recorded beside it (`DiskBaseline`) is read back and compared
//! ONLY when the fingerprint differs (see `disk_verdict`).

use std::io;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::content_hash::{ContentHash, WriteProbe};
use crate::disk_verdict::DiskVerdict;

/// One observation of a path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiskFingerprint {
    /// The path did not exist.
    Missing,
    Present {
        len: u64,
        modified_nanos: u128,
        /// File identity on Unix; `0` where the platform has none.
        inode: u64,
    },
    /// Never observed: a baseline that equals no file, so a check against it
    /// always reads "changed". The editor records it for a document whose base
    /// file it never saw (a recovered one), so the first save asks first.
    Stale,
}

impl DiskFingerprint {
    /// Observe `path`. A missing file is a normal observation; any other
    /// failure to stat it is an error, so a caller never treats "could not
    /// look" as "unchanged".
    pub fn capture(path: &Path) -> io::Result<Self> {
        match std::fs::metadata(path) {
            Ok(metadata) => Ok(Self::from_metadata(&metadata)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::Missing),
            Err(error) => Err(error),
        }
    }

    /// The observation `metadata` describes. A writer that still holds the
    /// file it is about to rename into place reads it from the open handle
    /// (`File::metadata`), so the answer belongs to that very file.
    pub fn from_metadata(metadata: &std::fs::Metadata) -> Self {
        let modified_nanos = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |elapsed| elapsed.as_nanos());
        #[cfg(unix)]
        let inode = std::os::unix::fs::MetadataExt::ino(metadata);
        #[cfg(not(unix))]
        let inode = 0;
        Self::Present {
            len: metadata.len(),
            modified_nanos,
            inode,
        }
    }
}

/// What the editor remembers about a file it read or wrote: the cheap
/// [`DiskFingerprint`] it compares first, and (when it had the bytes in hand)
/// the hash of that content, so a file that was merely touched or rewritten
/// with identical bytes can be told from a real change. The hash is NOT part
/// of the fingerprint's equality.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiskBaseline {
    pub fingerprint: DiskFingerprint,
    /// SHA-256 of the bytes read at load or written at save; `None` when the
    /// editor never had them (an older entry, a stale record, a file too big
    /// to hash): the check then falls back to the fingerprint alone.
    pub content: Option<ContentHash>,
    /// When the editor last knew the file matched this record.
    pub recorded_at: SystemTime,
}

impl DiskBaseline {
    pub fn new(fingerprint: DiskFingerprint, content: Option<ContentHash>) -> Self {
        Self {
            fingerprint,
            content,
            recorded_at: SystemTime::now(),
        }
    }

    /// A record with no content hash.
    pub fn from_fingerprint(fingerprint: DiskFingerprint) -> Self {
        Self::new(fingerprint, None)
    }

    /// The "never observed" record: every check against it reads "changed".
    pub fn stale() -> Self {
        Self::from_fingerprint(DiskFingerprint::Stale)
    }

    /// Whether this record can vouch for anything: not `Stale`.
    pub fn is_known(&self) -> bool {
        self.fingerprint != DiskFingerprint::Stale
    }
}

impl From<DiskFingerprint> for DiskBaseline {
    fn from(fingerprint: DiskFingerprint) -> Self {
        Self::from_fingerprint(fingerprint)
    }
}

/// Why a file may not be overwritten.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiskCheckError {
    /// The file is not what the editor last saw.
    Changed,
    /// The file could not be examined.
    Unreadable(String),
}

/// `Ok` when `path` still looks like `baseline`, when it was only touched
/// (same content), or when it already holds exactly what is about to be
/// written (`would_write`, asked only when the content hash cannot decide).
pub fn check_unchanged(
    baseline: &DiskBaseline,
    path: &Path,
    would_write: impl FnOnce() -> Option<WriteProbe>,
) -> Result<(), DiskCheckError> {
    match crate::disk_verdict::judge(baseline, path, would_write) {
        DiskVerdict::Unchanged | DiskVerdict::Touched(_) | DiskVerdict::WouldWriteSame => Ok(()),
        DiskVerdict::Missing | DiskVerdict::Changed(_) => Err(DiskCheckError::Changed),
        DiskVerdict::Unreadable(detail) => Err(DiskCheckError::Unreadable(detail)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stale_baseline_matches_no_file() {
        let dir = std::env::temp_dir().join(format!("openpencil-stale-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.op");
        let stale = DiskBaseline::stale();
        assert_eq!(
            check_unchanged(&stale, &file, || None),
            Err(DiskCheckError::Changed)
        );
        std::fs::write(&file, b"one").unwrap();
        assert_eq!(
            check_unchanged(&stale, &file, || None),
            Err(DiskCheckError::Changed)
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    fn scratch(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "openpencil-disk-fingerprint-{tag}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("scratch dir");
        dir
    }

    #[test]
    fn an_untouched_file_matches_and_a_missing_file_is_an_observation() {
        let dir = scratch("same");
        let file = dir.join("a.op");
        assert_eq!(
            DiskFingerprint::capture(&file).unwrap(),
            DiskFingerprint::Missing
        );
        std::fs::write(&file, b"one").unwrap();
        let baseline = DiskBaseline::from(DiskFingerprint::capture(&file).unwrap());
        assert_eq!(check_unchanged(&baseline, &file, || None), Ok(()));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_rewrite_a_delete_and_a_creation_are_all_changes() {
        let dir = scratch("changed");
        let file = dir.join("a.op");
        std::fs::write(&file, b"one").unwrap();
        let baseline = DiskBaseline::from(DiskFingerprint::capture(&file).unwrap());
        // Same length, so only the modification time or inode can tell.
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(&file, b"two").unwrap();
        assert_eq!(
            check_unchanged(&baseline, &file, || None),
            Err(DiskCheckError::Changed)
        );
        std::fs::remove_file(&file).unwrap();
        assert_eq!(
            check_unchanged(&baseline, &file, || None),
            Err(DiskCheckError::Changed)
        );
        assert_eq!(
            check_unchanged(&DiskBaseline::from(DiskFingerprint::Missing), &file, || {
                None
            }),
            Ok(()),
            "a file that was missing and still is, is unchanged"
        );
        std::fs::write(&file, b"x").unwrap();
        assert_eq!(
            check_unchanged(&DiskBaseline::from(DiskFingerprint::Missing), &file, || {
                None
            }),
            Err(DiskCheckError::Changed)
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}
