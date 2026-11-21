//! The headless `--mcp` / `--mcp-http` server's guard on the file it serves.
//!
//! The server loads its file once and then writes it after every successful
//! write. Without a look at the disk, a newer version written meanwhile by the
//! desktop app, by git or by another process (and an Overwrite the user chose
//! there) would be replaced by the version this process still holds. So the
//! process keeps the [`DiskBaseline`] of what it last READ or WROTE of that
//! file and judges the disk against it before every write, with the same
//! verdict the desktop uses (`disk_verdict`):
//!
//! * unchanged, touched, or already holding the bytes about to be written =
//!   write, and record what the write left (observed at the rename);
//! * the file is gone = write (recreate, as Cmd+S does; nothing is overwritten);
//! * anything else = REFUSE with [`ChangedOnDisk`]. The in-memory change stays;
//!   the agent reloads the disk version (`open_document`) or keeps its work as
//!   a copy (`save_document` with a new `filePath`, never refused).
//!
//! Only the served file is guarded (`open_guarded`). A per-call `filePath` is
//! loaded and written inside one call and keeps no record.

use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use op_editor_core::EditorState;

use super::tool_profile::McpAccessProfile;
use super::McpServeError;
use crate::content_hash::ContentHash;
use crate::disk_fingerprint::{DiskBaseline, DiskFingerprint};
use crate::disk_verdict::{judge, DiskVerdict};

/// What this process last read or wrote of each guarded file, by canonical
/// path. Never held across file I/O.
static RECORDS: Mutex<Option<HashMap<PathBuf, DiskBaseline>>> = Mutex::new(None);

fn identity(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

fn record(path: &Path, baseline: DiskBaseline) {
    RECORDS
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .get_or_insert_with(HashMap::new)
        .insert(identity(path), baseline);
}

fn recorded(path: &Path) -> Option<DiskBaseline> {
    RECORDS
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .as_ref()
        .and_then(|records| records.get(&identity(path)).copied())
}

/// A file opened for serving.
pub(super) struct Opened {
    pub state: EditorState,
    /// SHA-256 of the bytes the state was parsed from, when known.
    pub content_hash: Option<ContentHash>,
    /// The load itself wrote the file (an empty file became the blank document).
    pub editor_wrote_it: bool,
}

/// Load a file this server is about to serve and edit: an empty `.op` file
/// opens as the blank starter document and is formatted on disk, exactly as the
/// desktop does. Every other file loads as before.
pub(super) fn open_file(path: &Path) -> Result<Opened, McpServeError> {
    let opened = crate::doc_io::load_initializing_empty_op_file(path, op_editor_core::Locale::EnUs)
        .map_err(|error| McpServeError::Document(format!("load {}: {error}", path.display())))?;
    let editor_wrote_it = opened.empty_file.is_some();
    if editor_wrote_it {
        eprintln!(
            "openpencil-desktop mcp: {} was empty; opened as a blank document",
            path.display()
        );
    }
    Ok(Opened {
        state: opened.loaded.state,
        content_hash: opened.loaded.content_hash,
        editor_wrote_it,
    })
}

/// [`open_file`] for the served document, and start guarding its file. The
/// fingerprint is taken BEFORE the read, so a change during the read shows up
/// as a difference (the record is then `Stale`, and a write is refused until a
/// reload) instead of being taken for what was read.
pub(super) fn open_guarded(path: &Path) -> Result<EditorState, McpServeError> {
    let before = DiskFingerprint::capture(path).ok();
    let opened = open_file(path)?;
    let baseline = match (before, DiskFingerprint::capture(path)) {
        (_, Ok(now)) if opened.editor_wrote_it => DiskBaseline::from_fingerprint(now),
        (Some(before), Ok(now)) if before == now => DiskBaseline::new(before, opened.content_hash),
        _ => DiskBaseline::stale(),
    };
    record(path, baseline);
    Ok(opened.state)
}

/// The file changed on disk since this process last read or wrote it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ChangedOnDisk {
    pub path: PathBuf,
    /// When the file on disk was last modified.
    pub changed_at: Option<SystemTime>,
    pub now: SystemTime,
}

impl ChangedOnDisk {
    /// The sentence an agent reads. `can_reload` says whether the profile
    /// offers `open_document` (the lean catalog does not: only a new server
    /// or the full catalog can reload there).
    pub(super) fn message(&self, can_reload: bool) -> String {
        let when = match self.changed_at {
            Some(changed_at) => format!(
                " at {} ({})",
                crate::clock_time::clock_time(changed_at),
                time_ago(changed_at, self.now)
            ),
            None => String::new(),
        };
        let recovery = if can_reload {
            "To keep the unsaved changes, first call save_document with a new filePath; then \
             call open_document to reload the disk version (every change not saved yet is dropped)"
        } else {
            "To keep the unsaved changes, call save_document with a new filePath; this catalog \
             has no open_document, so then reconnect with the full tool catalog and call \
             open_document to reload the disk version, or restart the server"
        };
        format!(
            "{} changed on disk{when}; nothing was saved. {recovery}",
            self.path.display()
        )
    }
}

impl fmt::Display for ChangedOnDisk {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message(true))
    }
}

fn time_ago(from: SystemTime, now: SystemTime) -> String {
    let seconds = now
        .duration_since(from)
        .map_or(0, |elapsed| elapsed.as_secs());
    match seconds {
        0..=59 => "just now".to_string(),
        60..=3599 => format!("{} min ago", seconds / 60),
        3600..=86_399 => format!("{} h ago", seconds / 3600),
        _ => format!("{} d ago", seconds / 86_400),
    }
}

/// Why a headless write did not happen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum SaveRefusal {
    ChangedOnDisk(ChangedOnDisk),
    Failed(McpServeError),
}

impl fmt::Display for SaveRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ChangedOnDisk(changed) => changed.fmt(f),
            Self::Failed(error) => error.fmt(f),
        }
    }
}

impl From<SaveRefusal> for McpServeError {
    fn from(refusal: SaveRefusal) -> Self {
        match refusal {
            SaveRefusal::Failed(error) => error,
            SaveRefusal::ChangedOnDisk(changed) => McpServeError::Document(changed.to_string()),
        }
    }
}

/// Serialize through the same streaming, atomic path as desktop Save, as the
/// headless writer.
fn write(state: &EditorState, path: &Path) -> Result<crate::doc_io::WrittenFile, McpServeError> {
    use crate::doc_io::version_backup::{with_origin, WrittenBy};
    with_origin(WrittenBy::Headless, || {
        crate::doc_io::save_to_path_observed(state, path)
    })
    .map_err(|error| McpServeError::Document(format!("save {}: {error}", path.display())))
}

/// Write `state` to the served file `path`, unless the disk changed since this
/// process last read or wrote it. A path that is not guarded (a per-call
/// `filePath`) is written as before.
pub(super) fn save(state: &EditorState, path: &Path) -> Result<(), SaveRefusal> {
    let Some(baseline) = recorded(path) else {
        return write(state, path).map(|_| ()).map_err(SaveRefusal::Failed);
    };
    match judge(&baseline, path, || {
        crate::doc_io::probe_save_bytes(state).ok()
    }) {
        // A file that is gone is recreated; nothing is overwritten.
        DiskVerdict::Unchanged
        | DiskVerdict::Touched(_)
        | DiskVerdict::WouldWriteSame
        | DiskVerdict::Missing => {}
        DiskVerdict::Changed(facts) => {
            let changed_at = match facts.current {
                DiskFingerprint::Present { modified_nanos, .. } if modified_nanos > 0 => Some(
                    UNIX_EPOCH
                        + std::time::Duration::from_nanos(
                            modified_nanos.min(u64::MAX as u128) as u64
                        ),
                ),
                _ => None,
            };
            return Err(SaveRefusal::ChangedOnDisk(ChangedOnDisk {
                path: path.to_path_buf(),
                changed_at,
                now: SystemTime::now(),
            }));
        }
        DiskVerdict::Unreadable(detail) => {
            return Err(SaveRefusal::Failed(McpServeError::Document(format!(
                "cannot examine {} before saving: {detail}",
                path.display()
            ))));
        }
    }
    let written = write(state, path).map_err(SaveRefusal::Failed)?;
    record(path, written.baseline());
    Ok(())
}

/// The `[ChangedOnDisk]` answer to the call `id` made.
pub(super) fn refusal_response(
    id: op_mcp::RequestId,
    changed: &ChangedOnDisk,
    profile: McpAccessProfile,
) -> String {
    op_mcp::tool_response_to_json(&op_mcp::ToolResponse::Err {
        id,
        code: op_mcp::ToolErrorCode::ChangedOnDisk,
        message: changed.message(profile.lists("open_document")),
    })
}

/// `open_document` for the served file (no `filePath`, the live-canvas
/// spelling, or its own path) when the disk holds something this process has
/// not read: reload it, so the agent works on the disk version. Replaces the
/// in-memory document (an unsaved change is dropped) and starts a new record.
/// `None` lets the call proceed against whatever is in memory now; `Some` is a
/// failed reload (the old document stays).
pub(super) fn reload_for_open_document(
    line: &str,
    path: &Path,
    state: &mut EditorState,
    profile: McpAccessProfile,
) -> Option<ReloadOutcome> {
    let call = op_mcp::parse_tool_call(line.trim())?;
    if call.tool != "open_document" || profile.refuse_call(&call.tool, &call.arguments).is_some() {
        return None;
    }
    let names_served_file = call
        .arguments
        .get("filePath")
        .map(|value| value.trim())
        .filter(|value| !value.is_empty())
        .is_none_or(|value| {
            super::file_path::LIVE_CANVAS_SENTINELS.contains(&value)
                || super::file_path::same_path(Path::new(value), path)
        });
    let baseline = recorded(path).filter(|_| names_served_file)?;
    match judge(&baseline, path, || None) {
        DiskVerdict::Touched(refreshed) => {
            record(path, refreshed);
            None
        }
        DiskVerdict::Changed(_) => Some(match open_guarded(path) {
            Ok(reloaded) => {
                *state = reloaded;
                eprintln!(
                    "openpencil-desktop mcp: {} changed on disk; reloaded it",
                    path.display()
                );
                ReloadOutcome::Reloaded
            }
            Err(error) => ReloadOutcome::Failed(call.id, error),
        }),
        _ => None,
    }
}

/// What [`reload_for_open_document`] did.
pub(super) enum ReloadOutcome {
    /// The disk version is in memory now.
    Reloaded,
    /// The disk version could not be loaded (a file with conflict markers, say);
    /// the old document and its record are untouched.
    Failed(op_mcp::RequestId, McpServeError),
}

impl ReloadOutcome {
    /// The error answer when the reload failed.
    pub(super) fn failure_response(self) -> Option<String> {
        match self {
            Self::Reloaded => None,
            Self::Failed(id, error) => {
                Some(op_mcp::tool_response_to_json(&op_mcp::ToolResponse::Err {
                    id,
                    code: op_mcp::ToolErrorCode::ToolFailed,
                    message: format!("the file changed on disk but could not be reloaded: {error}"),
                }))
            }
        }
    }
}

#[cfg(test)]
#[path = "headless_disk_tests.rs"]
mod tests;
