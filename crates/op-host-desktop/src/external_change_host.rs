//! Noticing, early, that a file an open tab is bound to changed on disk.
//!
//! WHEN: the window regains focus, a tab becomes the one on screen, and every
//! dock rescan tick (itself focused-window-only). WHAT: a stat of each open
//! file against the editor's record; only a differing fingerprint is read, once
//! (see `disk_verdict`), and at most one file is judged per frame. The decision
//! is the pure `external_change::decide`; this file gathers its facts and acts.

use std::time::SystemTime;

use op_editor_core::editor_toast::EditorToastLevel;
use op_host_services::disk_fingerprint::DiskFingerprint;
use op_host_services::disk_verdict::{judge_observed, DiskVerdict};

use super::external_change::{decide, ExternalAction, TabFacts};
use super::external_reload_host::ReloadOutcome;
use crate::DesktopApp;

/// What one file's check amounted to.
enum Checked {
    /// Nothing to do, and no file was read.
    Idle,
    /// The tab could not be acted on yet.
    Deferred,
    /// Something was judged (the file may have been read): one per frame.
    Judged { repaint: bool },
}

impl DesktopApp {
    /// Check every open file at the next chance.
    pub(crate) fn request_external_check(&mut self) {
        self.sync_active_slot();
        let open: Vec<_> = self.documents.slot_paths().into_iter().flatten().collect();
        self.disk_baselines.external.request_all(&open);
    }

    /// A tab became the one on screen: look at its file first.
    pub(crate) fn request_external_check_of_active(&mut self) {
        if let Some(path) = self.current_path.clone() {
            self.disk_baselines.external.request_first(&path);
        }
    }

    /// Judge one file now, outside the per-frame queue: an agent run on it just
    /// ended and its autosave must not meet a stale record. Returns whether the
    /// screen needs a repaint.
    pub(crate) fn check_external_change_now(&mut self, path: &std::path::Path) -> bool {
        matches!(
            self.check_external_change(path),
            Checked::Judged { repaint: true }
        )
    }

    /// Run the checks that are due. Call once per frame, after the background
    /// saves were polled. Returns whether the screen needs a repaint.
    pub(crate) fn pump_external_changes(&mut self) -> bool {
        if !self.window_focused() {
            return false;
        }
        let serial = self.dock_scan_serial();
        if self.disk_baselines.external.scan_advanced(serial) {
            self.request_external_check();
        }
        // A file that is being written by our own save is judged after it.
        if !self.disk_baselines.external.has_pending() || self.save_session.is_active() {
            return false;
        }
        self.sweep_disk_baselines();
        let mut repaint = false;
        while let Some(path) = self.disk_baselines.external.next() {
            match self.check_external_change(&path) {
                Checked::Idle => {}
                Checked::Deferred => self.disk_baselines.external.defer(path),
                Checked::Judged { repaint: changed } => {
                    repaint |= changed;
                    break;
                }
            }
        }
        let more = self.disk_baselines.external.has_pending();
        self.disk_baselines.external.requeue_deferred();
        // A changed mark reaches the dock and the info bar through the next
        // frame's publish; the next judgement waits for a frame of its own.
        if repaint || more {
            self.request_redraw(repaint);
        }
        repaint
    }

    fn check_external_change(&mut self, path: &std::path::Path) -> Checked {
        let Some(index) = self.documents.index_of_path(path) else {
            return Checked::Idle;
        };
        // A record that vouches for nothing (recovered, never recorded) is the
        // Save prompt's business, not a "changed on disk" mark.
        let Some(baseline) = self.disk_baselines.get(path).filter(|b| b.is_known()) else {
            return Checked::Idle;
        };
        let Ok(current) = DiskFingerprint::capture(path) else {
            return Checked::Idle;
        };
        if current == baseline.fingerprint {
            let was_marked = self.disk_baselines.external.is_marked(path);
            self.disk_baselines.external.clear(path);
            return if was_marked {
                Checked::Judged { repaint: true }
            } else {
                Checked::Idle
            };
        }
        let verdict = if self.disk_baselines.external.is_known_changed(path, current) {
            DiskVerdict::Changed(op_host_services::disk_verdict::ChangedFacts {
                current,
                would_write_len: None,
            })
        } else {
            judge_observed(&baseline, current, path, || None)
        };
        let facts = self.external_tab_facts(index, path);
        let mut action = decide(&verdict, &facts);
        // A file that already failed to load at this very state is not parsed
        // again: it stays marked until it changes.
        if action == ExternalAction::Reload
            && self.disk_baselines.external.reload_failed_at(path, current)
        {
            action = ExternalAction::MarkChanged;
        }
        let marked_before = self.disk_baselines.external.is_marked(path);
        if matches!(verdict, DiskVerdict::Changed(_)) {
            self.disk_baselines.external.note_changed(path, current);
        }
        let repaint = match action {
            ExternalAction::Retry => return Checked::Deferred,
            ExternalAction::Nothing => {
                if let DiskVerdict::Touched(refreshed) = verdict {
                    // Same bytes under a new mtime / inode: not a change.
                    self.disk_baselines.record(path, refreshed);
                }
                self.disk_baselines.external.clear(path);
                marked_before
            }
            ExternalAction::MarkChanged => {
                match self.try_auto_merge(index, path, current, &facts, SystemTime::now()) {
                    Ok(summary) => {
                        if summary.is_worth_a_toast() {
                            self.toast_merged_from_disk(&summary);
                        }
                        true
                    }
                    Err(decline) => {
                        if decline.is_worth_logging() {
                            eprintln!("[merge] {}: not merged: {decline}", path.display());
                        }
                        self.disk_baselines.external.mark(path);
                        if decline.is_a_short_wait() {
                            return Checked::Deferred;
                        }
                        !marked_before
                    }
                }
            }
            ExternalAction::Reload => {
                self.disk_baselines.external.note_reload_attempt();
                match self.reload_document_from_disk(index) {
                    ReloadOutcome::Reloaded => {
                        self.toast_reloaded_from_disk(path);
                        true
                    }
                    ReloadOutcome::Failed(reason) => {
                        // The file differs and cannot be loaded (half-written
                        // by a git operation, conflict markers, invalid): keep
                        // the document, say so, and do not parse it again
                        // until it changes.
                        eprintln!("[external] {}: reload failed: {reason}", path.display());
                        self.disk_baselines
                            .external
                            .note_reload_failed(path, current);
                        self.disk_baselines.external.mark(path);
                        !marked_before
                    }
                }
            }
        };
        Checked::Judged { repaint }
    }

    fn external_tab_facts(&self, index: usize, path: &std::path::Path) -> TabFacts {
        let active = index == self.documents.active_index();
        let id = self.documents.id_at(index);
        TabFacts {
            dirty: self.documents.is_dirty(index, self.document_is_dirty()),
            live_run: self.slot_has_live_run(index)
                || self
                    .autosave_deferred
                    .iter()
                    .any(|pending| Some(pending.id) == id),
            collaboration_bound: if active {
                self.host.editor_state().editor_ui.collab.binds_session()
            } else {
                self.documents
                    .parked_document(index)
                    .is_some_and(|parked| parked.collab_session_is_bound())
            },
            save_in_flight: self.save_session.targets_path(path),
            // A reload resets the draft state of the document on screen, so a
            // property field or a layer name being typed in counts as busy.
            busy: active
                && (self.host.pointer_gesture_in_progress()
                    || self.host.editor_state().ui.property_focus.is_some()
                    || self.host.editor_state().ui.layer_rename.is_some()
                    || self.document_switch_blocked().is_some()),
        }
    }

    fn toast_reloaded_from_disk(&mut self, path: &std::path::Path) {
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string());
        let now_ms = self.host.now_ms();
        self.host.editor_state_mut().editor_ui.show_toast(
            "dialog.reloadedFromDisk",
            vec![("name".to_string(), name)],
            EditorToastLevel::Info,
            now_ms,
        );
        self.host.mark_editor_state_dirty();
    }
}
