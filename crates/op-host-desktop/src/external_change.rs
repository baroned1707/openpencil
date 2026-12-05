//! A file an open tab is bound to changed on disk behind the editor's back (a
//! `git checkout` / `merge` / `pull`, another editor, an agent in another
//! worktree). This module holds the PURE part of noticing it: what to do given
//! what the disk says and what the tab is doing, and the small per-path memory
//! that keeps a periodic check from re-reading a 17 MB file every tick.
//! `external_change_host.rs` gathers the facts and acts.
//!
//! | the disk says                         | the tab                         | action          |
//! |----------------------------------------|---------------------------------|-----------------|
//! | same fingerprint, or same content      | any                             | nothing (a touch refreshes the record) |
//! | gone / unreadable                      | any                             | nothing (the dock marks a missing file) |
//! | changed                                | a save of it is in flight       | nothing yet (retry)     |
//! | changed                                | clean, no live run              | reload it silently      |
//! | changed                                | unsaved edits, or a live run, or a collaboration session | leave it; mark "changed on disk" |
//! | changed                                | clean but busy (gesture, switch blocked) | retry later |

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::path::{Path, PathBuf};

use op_host_services::disk_fingerprint::DiskFingerprint;
use op_host_services::disk_verdict::DiskVerdict;

/// What the tab is doing right now.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct TabFacts {
    /// Unsaved edits.
    pub(crate) dirty: bool,
    /// An agent run on it is live (it will write to it).
    pub(crate) live_run: bool,
    /// A collaboration session is bound to it.
    pub(crate) collaboration_bound: bool,
    /// A Cmd+S / Save As write of its file is queued or running.
    pub(crate) save_in_flight: bool,
    /// Something the user is doing makes a replacement unsafe right now (a
    /// drag or text edit on the document on screen, a document switch that is
    /// blocked).
    pub(crate) busy: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ExternalAction {
    Nothing,
    /// Look again on a later frame.
    Retry,
    /// Load the file into the tab; the tab had nothing to lose.
    Reload,
    /// Leave the document alone and mark its tab "changed on disk".
    MarkChanged,
}

pub(crate) fn decide(verdict: &DiskVerdict, tab: &TabFacts) -> ExternalAction {
    match verdict {
        DiskVerdict::Unchanged
        | DiskVerdict::Touched(_)
        | DiskVerdict::WouldWriteSame
        | DiskVerdict::Missing
        | DiskVerdict::Unreadable(_) => ExternalAction::Nothing,
        DiskVerdict::Changed(_) if tab.save_in_flight => ExternalAction::Retry,
        DiskVerdict::Changed(_) if tab.dirty || tab.live_run || tab.collaboration_bound => {
            ExternalAction::MarkChanged
        }
        DiskVerdict::Changed(_) if tab.busy => ExternalAction::Retry,
        DiskVerdict::Changed(_) => ExternalAction::Reload,
    }
}

/// The per-path memory of the external-change check, kept inside
/// `DiskBaselines`.
#[derive(Default)]
pub(crate) struct ExternalWatch {
    /// Tabs marked "changed on disk" (their document was left alone).
    marked: BTreeSet<PathBuf>,
    /// The fingerprint at which a path was last judged CHANGED. That verdict
    /// does not depend on what the tab is doing, so the same fingerprint is not
    /// read (hashed) again, however often the tab is looked at.
    known_changed: HashMap<PathBuf, DiskFingerprint>,
    /// The fingerprint at which loading the file into its tab failed (a merge
    /// left conflict markers in it, say): a file that cannot be parsed is not
    /// parsed again until it changes.
    reload_failed: HashMap<PathBuf, DiskFingerprint>,
    /// The fingerprint at which an automatic merge was judged impossible (an
    /// abort, an unparsable file, a failed backup): it is not parsed and merged
    /// again until the file changes.
    merge_declined: HashMap<PathBuf, DiskFingerprint>,
    /// How many reloads were attempted (a parse of the whole file each).
    reload_attempts: u32,
    queue: VecDeque<PathBuf>,
    /// Paths to look at again on a later frame (the tab was busy).
    deferred: Vec<PathBuf>,
    /// The completed dock scan the last periodic check followed.
    last_scan_serial: u64,
}

impl ExternalWatch {
    pub(crate) fn is_marked(&self, path: &Path) -> bool {
        self.marked.contains(path)
    }

    pub(crate) fn mark(&mut self, path: &Path) {
        self.marked.insert(path.to_path_buf());
    }

    /// Remember that `path` is changed at `observed`.
    pub(crate) fn note_changed(&mut self, path: &Path, observed: DiskFingerprint) {
        self.known_changed.insert(path.to_path_buf(), observed);
    }

    /// Whether `observed` is the very state already judged changed.
    pub(crate) fn is_known_changed(&self, path: &Path, observed: DiskFingerprint) -> bool {
        self.known_changed.get(path) == Some(&observed)
    }

    /// A reload of `path` is about to parse it.
    pub(crate) fn note_reload_attempt(&mut self) {
        self.reload_attempts += 1;
    }

    #[cfg(test)]
    pub(crate) fn reload_attempts(&self) -> u32 {
        self.reload_attempts
    }

    pub(crate) fn note_reload_failed(&mut self, path: &Path, observed: DiskFingerprint) {
        self.reload_failed.insert(path.to_path_buf(), observed);
    }

    /// Whether loading `path` already failed at exactly this state.
    pub(crate) fn reload_failed_at(&self, path: &Path, observed: DiskFingerprint) -> bool {
        self.reload_failed.get(path) == Some(&observed)
    }

    pub(crate) fn note_merge_declined(&mut self, path: &Path, observed: DiskFingerprint) {
        self.merge_declined.insert(path.to_path_buf(), observed);
    }

    /// Whether merging `path` was already judged impossible at exactly this state.
    pub(crate) fn merge_declined_at(&self, path: &Path, observed: DiskFingerprint) -> bool {
        self.merge_declined.get(path) == Some(&observed)
    }

    /// The disk and the record agree again (reload, save, touch): forget it.
    pub(crate) fn clear(&mut self, path: &Path) {
        self.marked.remove(path);
        self.known_changed.remove(path);
        self.reload_failed.remove(path);
        self.merge_declined.remove(path);
    }

    /// Drop everything about files no tab holds any more.
    pub(crate) fn retain_open(&mut self, open: &[PathBuf]) {
        self.marked.retain(|path| open.contains(path));
        self.known_changed.retain(|path, _| open.contains(path));
        self.reload_failed.retain(|path, _| open.contains(path));
        self.merge_declined.retain(|path, _| open.contains(path));
        self.queue.retain(|path| open.contains(path));
        self.deferred.retain(|path| open.contains(path));
    }

    /// The renamed file keeps its mark.
    pub(crate) fn rename(&mut self, from: &Path, to: &Path) {
        if self.marked.remove(from) {
            self.marked.insert(to.to_path_buf());
        }
        if let Some(observed) = self.known_changed.remove(from) {
            self.known_changed.insert(to.to_path_buf(), observed);
        }
    }

    /// Check every path in `open`.
    pub(crate) fn request_all(&mut self, open: &[PathBuf]) {
        self.queue = open.iter().cloned().collect();
        self.deferred.clear();
    }

    /// Check `path` before anything else queued.
    pub(crate) fn request_first(&mut self, path: &Path) {
        self.queue.retain(|queued| queued != path);
        self.deferred.retain(|queued| queued != path);
        self.queue.push_front(path.to_path_buf());
    }

    pub(crate) fn next(&mut self) -> Option<PathBuf> {
        self.queue.pop_front()
    }

    /// `path` cannot be acted on now: look again on a later frame.
    pub(crate) fn defer(&mut self, path: PathBuf) {
        self.deferred.push(path);
    }

    /// Put the deferred paths back, behind what is still queued.
    pub(crate) fn requeue_deferred(&mut self) {
        let deferred = std::mem::take(&mut self.deferred);
        self.queue.extend(deferred);
    }

    pub(crate) fn has_pending(&self) -> bool {
        !self.queue.is_empty()
    }

    /// Whether a dock scan finished since the last periodic check; remembers it.
    pub(crate) fn scan_advanced(&mut self, completed_serial: u64) -> bool {
        let advanced = completed_serial != self.last_scan_serial;
        self.last_scan_serial = completed_serial;
        advanced
    }
}

#[cfg(test)]
#[path = "external_change_tests.rs"]
mod tests;
