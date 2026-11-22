//! Keep MY in-memory version of a document before an automatic merge replaces
//! it with the merge of that version and a changed file.
//!
//! `version_backup` keeps bytes that already sit on disk. The unsaved side of a
//! merge exists only in memory, so it is serialized (the very bytes a save
//! would write) into `<history root>/<hash of the file's path>/premerge/`,
//! beside that file's versions but outside their 20-version cap and their
//! size accounting, so a burst of merges can never push a real version out.
//! The newest [`KEEP_PREMERGE_VERSIONS`] stay. Restore by copying a file out of
//! that folder, like any other kept version.

use std::fmt;
use std::io::Write;
use std::path::{Path, PathBuf};

use super::canonical_save::write_serializable_document_with_thumbnails;
use super::version_backup::{
    ensure_private_dir, history_root, utc_stamp, versions_dir_in, BackupError, STORE_LOCK,
};
use super::{CanonicalSaveSnapshot, DocIoError};

/// How many merge backups are kept per file.
pub const KEEP_PREMERGE_VERSIONS: usize = 5;
const FOLDER: &str = "premerge";
const WRITE_BUFFER_BYTES: usize = 1024 * 1024;

/// Why the backup could not be made. The merge does not go ahead without it.
#[derive(Debug)]
pub enum PremergeError {
    /// The app has no settings directory to keep versions in.
    NoSettingsDir,
    /// A history folder could not be created or is not a plain directory.
    Folder(BackupError),
    /// The document could not be serialized into the backup file.
    Write(DocIoError),
    /// A file operation on the backup failed.
    Io {
        step: &'static str,
        source: std::io::Error,
    },
}

impl fmt::Display for PremergeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoSettingsDir => f.write_str("there is no settings directory"),
            Self::Folder(error) => write!(f, "{error}"),
            Self::Write(error) => write!(f, "write the backup: {error}"),
            Self::Io { step, source } => write!(f, "{step}: {source}"),
        }
    }
}

impl std::error::Error for PremergeError {}

/// [`write_premerge_backup_in`] for the user's settings directory.
pub fn write_premerge_backup(
    document: &Path,
    snapshot: &CanonicalSaveSnapshot,
) -> Result<PathBuf, PremergeError> {
    let settings = crate::settings_io::settings_dir().ok_or(PremergeError::NoSettingsDir)?;
    write_premerge_backup_in(&history_root(&settings), document, snapshot)
}

/// Serialize `snapshot` (my version of `document`) as a new backup under
/// `history_root` and return its path.
pub fn write_premerge_backup_in(
    history_root: &Path,
    document: &Path,
    snapshot: &CanonicalSaveSnapshot,
) -> Result<PathBuf, PremergeError> {
    let _guard = STORE_LOCK
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    let file_dir = versions_dir_in(history_root, document);
    let dir = file_dir.join(FOLDER);
    for folder in [history_root, file_dir.as_path(), dir.as_path()] {
        ensure_private_dir(folder).map_err(PremergeError::Folder)?;
    }
    let now_millis = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis());
    let temporary = dir.join(format!(".incoming-{}.tmp", std::process::id()));
    let _ = std::fs::remove_file(&temporary);
    let written = write_to(&temporary, snapshot);
    if let Err(error) = written {
        let _ = std::fs::remove_file(&temporary);
        return Err(error);
    }
    let mut offset = 0u128;
    let final_path = loop {
        let candidate = dir.join(format!("{}-premerge.op", utc_stamp(now_millis + offset)));
        if std::fs::symlink_metadata(&candidate).is_err() {
            break candidate;
        }
        offset += 1;
    };
    if let Err(source) = std::fs::rename(&temporary, &final_path) {
        let _ = std::fs::remove_file(&temporary);
        return Err(PremergeError::Io {
            step: "publish the backup",
            source,
        });
    }
    prune(&dir);
    Ok(final_path)
}

fn write_to(path: &Path, snapshot: &CanonicalSaveSnapshot) -> Result<(), PremergeError> {
    let file =
        super::version_backup::create_private_file(path).map_err(|source| PremergeError::Io {
            step: "create the backup",
            source,
        })?;
    let mut writer = std::io::BufWriter::with_capacity(WRITE_BUFFER_BYTES, file);
    write_serializable_document_with_thumbnails(
        &mut writer,
        snapshot.document(),
        snapshot.editor_meta(),
        snapshot.image_thumbnails(),
    )
    .map_err(PremergeError::Write)?;
    writer.flush().map_err(|source| PremergeError::Io {
        step: "flush the backup",
        source,
    })?;
    let file = writer.into_inner().map_err(|error| PremergeError::Io {
        step: "flush the backup",
        source: error.into_error(),
    })?;
    file.sync_all().map_err(|source| PremergeError::Io {
        step: "sync the backup",
        source,
    })
}

/// Remove all but the newest [`KEEP_PREMERGE_VERSIONS`] backups in `dir`.
fn prune(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            (name.ends_with("-premerge.op") && entry.metadata().is_ok_and(|meta| meta.is_file()))
                .then_some(name)
        })
        .collect();
    names.sort();
    let excess = names.len().saturating_sub(KEEP_PREMERGE_VERSIONS);
    for name in names.into_iter().take(excess) {
        let _ = std::fs::remove_file(dir.join(name));
    }
}

#[cfg(test)]
#[path = "premerge_backup_tests.rs"]
mod tests;
