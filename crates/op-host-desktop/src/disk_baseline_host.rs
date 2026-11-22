//! What each open document's file looked like when the editor last read or
//! wrote it (`DiskFingerprint`), so an agent's in-place save and the autosave
//! at the end of a run can refuse to replace a file somebody else changed.
//!
//! The map is keyed by the file path, not by document: a Cmd+S completion
//! knows the path it wrote, and a Save As or a tab rename simply produces a
//! path with no entry, which the next sweep records. A sweep also drops the
//! entry of every file no tab holds any more, so a file closed and opened again
//! later starts from a fresh baseline instead of the old one.
//!
//! The first sight of a path (the sweep runs once per frame, so within a frame
//! of the file being opened) records the file as it is then. Only paths
//! without an entry cost a `stat`; an idle frame does no file-system work.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use op_host_services::content_hash::ContentHash;
use op_host_services::disk_fingerprint::{DiskBaseline, DiskFingerprint};

use crate::DesktopApp;

#[path = "auto_merge.rs"]
pub(crate) mod auto_merge;
#[path = "auto_merge_host.rs"]
mod auto_merge_host;
#[path = "disk_base_host.rs"]
pub(crate) mod disk_base_host;
#[path = "external_change.rs"]
pub(crate) mod external_change;
#[path = "external_change_host.rs"]
mod external_change_host;
#[path = "external_reload_host.rs"]
pub(crate) mod external_reload_host;

use disk_base_host::DiskBases;
use external_change::ExternalWatch;

/// The recorded on-disk state of every file an open tab is bound to.
#[derive(Default)]
pub(crate) struct DiskBaselines {
    entries: HashMap<PathBuf, DiskBaseline>,
    /// What the external-change check knows (`external_change.rs`).
    pub(crate) external: ExternalWatch,
    /// The document each file held when the editor last read or wrote it, the
    /// BASE of an automatic merge (`disk_base_host.rs`).
    pub(crate) bases: DiskBases,
}

impl DiskBaselines {
    /// Drop the entries of files no tab holds, and record the files that have
    /// none yet. `open` is every path some tab is bound to.
    pub(crate) fn sweep(&mut self, open: &[PathBuf]) {
        self.entries.retain(|path, _| open.contains(path));
        self.external.retain_open(open);
        self.bases.retain_open(open);
        for path in open {
            if !self.entries.contains_key(path) {
                if let Ok(fingerprint) = DiskFingerprint::capture(path) {
                    self.entries
                        .insert(path.clone(), DiskBaseline::from_fingerprint(fingerprint));
                }
            }
        }
    }

    /// The editor just read or wrote `path`: this is what it left there (with
    /// the hash of its bytes when the editor had them in hand).
    pub(crate) fn record(&mut self, path: &Path, baseline: DiskBaseline) {
        self.entries.insert(path.to_path_buf(), baseline);
        // The record and the disk agree again: no "changed on disk" to show.
        // A `Stale` record (the writer saw somebody else replace the file at
        // the rename) agrees with nothing, so it clears nothing.
        if baseline.is_known() {
            self.external.clear(path);
        }
    }

    /// [`Self::record`] for a write whose result is read back from disk.
    pub(crate) fn record_from_disk(&mut self, path: &Path) {
        match DiskFingerprint::capture(path) {
            Ok(fingerprint) => self.record(path, DiskBaseline::from_fingerprint(fingerprint)),
            // Unknown state: forget it, so the next in-place save refuses
            // instead of trusting a stale record.
            Err(_) => {
                self.entries.remove(path);
            }
        }
    }

    /// The editor holds a document bound to `path` that it cannot vouch for
    /// against the file (a recovered document, or a file that changed while it
    /// was being read). The sweep never replaces this entry, and every check
    /// against it reads "changed", so the next save asks before overwriting.
    pub(crate) fn mark_stale(&mut self, path: &Path) {
        self.entries
            .insert(path.to_path_buf(), DiskBaseline::stale());
    }

    /// A tab's file was renamed: the same file, so the same record. (A rename
    /// keeps size, modification time and inode.) Moving it, rather than reading
    /// the new name from disk, keeps a change somebody made before the rename
    /// visible.
    pub(crate) fn rename(&mut self, from: &Path, to: &Path) {
        if let Some(record) = self.entries.remove(from) {
            self.entries.insert(to.to_path_buf(), record);
        }
        self.external.rename(from, to);
        self.bases.rename(from, to);
    }

    pub(crate) fn get(&self, path: &Path) -> Option<DiskBaseline> {
        self.entries.get(path).copied()
    }
}

/// The hash of `path` for a file the editor just parsed through a path that
/// does not report the hash of the bytes it read (a git reload): read it back,
/// and trust it only if the file still looks exactly as it did before the
/// parse (`before`).
pub(crate) fn hash_of_unchanged_file(
    before: Option<DiskFingerprint>,
    path: &Path,
) -> Option<ContentHash> {
    let before = before.filter(|fingerprint| {
        matches!(fingerprint, DiskFingerprint::Present { len, .. }
            if *len <= op_host_services::content_hash::MAX_HASHED_BYTES)
    })?;
    if DiskFingerprint::capture(path).ok()? != before {
        return None;
    }
    let hash = op_host_services::content_hash::hash_file(path).ok()?;
    (DiskFingerprint::capture(path).ok()? == before).then_some(hash)
}

impl DesktopApp {
    /// Record what the file looked like when a document was LOADED from it, so
    /// the first save never sees "unknown" and a write between the load and the
    /// per-frame sweep can never become the baseline. `before` is the file as
    /// observed BEFORE it was read (a change after that reads as a difference,
    /// never as a match). `bound` is the file the document ended up bound to.
    ///
    /// * the editor itself wrote the file during the load (it initialised an
    ///   empty file, or a legacy upgrade created `bound`): the file as it is now;
    /// * untouched since `before`: `before`, with the hash of the bytes that
    ///   were read (`content_hash`);
    /// * it changed during the load and the editor did not write it: stale, so
    ///   the first save asks.
    pub(crate) fn record_baseline_after_load(
        &mut self,
        requested: &Path,
        bound: &Path,
        before: Option<DiskFingerprint>,
        editor_wrote_it: bool,
        content_hash: Option<ContentHash>,
    ) {
        if bound != requested || editor_wrote_it {
            self.disk_baselines.record_from_disk(bound);
            return;
        }
        match (before, DiskFingerprint::capture(bound)) {
            (Some(before), Ok(now)) if before == now => self
                .disk_baselines
                .record(bound, DiskBaseline::new(before, content_hash)),
            _ => self.disk_baselines.mark_stale(bound),
        }
    }

    /// Record the files of newly opened tabs and forget closed ones. Cheap
    /// when nothing changed; call it once per frame before anything that may
    /// save a document in place.
    pub(crate) fn sweep_disk_baselines(&mut self) {
        self.guard_merge_undo();
        self.sync_active_slot();
        let open: Vec<PathBuf> = self.documents.slot_paths().into_iter().flatten().collect();
        self.disk_baselines.sweep(&open);
        self.refresh_disk_bases();
    }
}

#[cfg(test)]
#[path = "disk_baseline_host_tests.rs"]
mod tests;
