//! Merge a changed file into the unsaved tab it belongs to. The rules and the
//! reasons to decline are in `auto_merge.rs`; this file does the work.
//!
//! Order matters, and nothing is changed until the last step can no longer fail:
//!
//! 1. gate: setting, tab state, deferrals (collaboration, save in flight, a
//!    field being edited, a live agent run), the BASE, a settled file;
//! 2. parse THEIRS with the loader a reload uses (UI thread, like a reload);
//! 3. merge a clone of MINE with the BASE and THEIRS (`op_opmerge::typed`);
//! 4. write MINE's bytes to the pre-merge backup;
//! 5. install the merged document as ONE undo step (epoch bumped);
//! 6. the baseline and the BASE become THEIRS, the 'changed on disk' mark goes.
//!
//! The tab stays dirty, so the next Save writes the merged document without a
//! conflict prompt. Cmd+Z on the merge step puts back MINE-before-merge while
//! the baseline is THEIRS, so that undo marks the baseline `Stale` (see
//! `guard_merge_undo`): the next Save asks first.

use std::path::Path;
use std::time::SystemTime;

use op_editor_core::editor_toast::EditorToastLevel;
use op_editor_core::{EditorState, SharedDoc};
use op_host_services::disk_fingerprint::{DiskBaseline, DiskFingerprint};
use op_host_services::doc_io::premerge_backup::write_premerge_backup;
use op_host_services::doc_io::{
    load_editor_state_with_report, CanonicalSaveSnapshot, LoadedEditorState,
};
use op_opmerge::typed::merge;

use super::auto_merge::{is_still_settling, MergeDecline, MergeSummary};
use super::external_change::TabFacts;
use crate::DesktopApp;

/// MINE as the merge needs it, taken from the tab's live state.
struct MineSnapshot {
    /// A deep copy the merge may consume: an abort must never touch the live
    /// document.
    document: jian_ops_schema::PenDocument,
    /// The same document, shared with undo history: what the backup writes and
    /// what the merged result is compared with.
    shared: CanonicalSaveSnapshot,
}

impl DesktopApp {
    /// Merge `path`'s file, which differs from the editor's record (`current`),
    /// into the dirty tab at `index`. `Err` means NOTHING was changed.
    pub(crate) fn try_auto_merge(
        &mut self,
        index: usize,
        path: &Path,
        current: DiskFingerprint,
        facts: &TabFacts,
        now: SystemTime,
    ) -> Result<MergeSummary, MergeDecline> {
        let base = self.auto_merge_gate(index, path, current, facts, now)?;
        match self.merge_changed_file(index, path, current, &base) {
            Ok(summary) => Ok(summary),
            Err(decline) => {
                if decline.is_final_for_this_file_state() {
                    self.disk_baselines
                        .external
                        .note_merge_declined(path, current);
                }
                Err(decline)
            }
        }
    }

    fn auto_merge_gate(
        &self,
        index: usize,
        path: &Path,
        current: DiskFingerprint,
        facts: &TabFacts,
        now: SystemTime,
    ) -> Result<SharedDoc, MergeDecline> {
        let enabled = self
            .host
            .editor_state()
            .editor_ui
            .agent_settings
            .auto_merge_external_changes;
        if !enabled {
            return Err(MergeDecline::SettingOff);
        }
        if !facts.dirty {
            return Err(MergeDecline::NotDirty);
        }
        if facts.collaboration_bound {
            return Err(MergeDecline::CollaborationBound);
        }
        if facts.save_in_flight {
            return Err(MergeDecline::SaveInFlight);
        }
        if facts.busy {
            return Err(MergeDecline::Busy);
        }
        // `facts.live_run` also counts a run end whose autosave still waits:
        // that one merges (the autosave then writes the merged document).
        if self.slot_has_live_run(index) {
            return Err(MergeDecline::RunLive);
        }
        if self
            .disk_baselines
            .external
            .merge_declined_at(path, current)
        {
            return Err(MergeDecline::AlreadyDeclined);
        }
        let baseline = self
            .disk_baselines
            .get(path)
            .filter(DiskBaseline::is_known)
            .ok_or(MergeDecline::NoBase)?;
        let base = self
            .disk_baselines
            .bases
            .paired(path, &baseline)
            .cloned()
            .ok_or(MergeDecline::NoBase)?;
        if is_still_settling(&current, now) {
            return Err(MergeDecline::Settling);
        }
        Ok(base)
    }

    fn merge_changed_file(
        &mut self,
        index: usize,
        path: &Path,
        current: DiskFingerprint,
        base: &SharedDoc,
    ) -> Result<MergeSummary, MergeDecline> {
        let (theirs, theirs_hash) = self.load_theirs(path, current)?;
        // The kept BASE of the next merge is THEIRS itself. One copy; the
        // merge below consumes `theirs`, so nothing else of it is cloned.
        let theirs_base = SharedDoc::capture(&theirs, None);
        let mine = self
            .read_tab_document(index, |state| MineSnapshot {
                document: state.doc.clone(),
                shared: CanonicalSaveSnapshot::capture(state),
            })
            .ok_or(MergeDecline::SlotUnavailable)?;
        let started = std::time::Instant::now();
        let outcome =
            merge(base.materialize(), mine.document, theirs).map_err(MergeDecline::Aborted)?;
        let merged_shared = SharedDoc::capture(&outcome.merged, Some(mine.shared.document()));
        let document_changed = &merged_shared != mine.shared.document();
        drop(merged_shared);
        eprintln!(
            "[merge] {}: merged in {:.1} ms ({:?}, document {})",
            path.display(),
            started.elapsed().as_secs_f64() * 1_000.0,
            outcome.report,
            if document_changed {
                "changed"
            } else {
                "unchanged"
            }
        );
        if document_changed {
            // Nothing is lost: MINE's own bytes are kept before it is replaced.
            let backup =
                write_premerge_backup(path, &mine.shared).map_err(MergeDecline::BackupFailed)?;
            eprintln!("[merge] kept the unsaved version as {}", backup.display());
            self.install_merged_document(index, outcome.merged, &outcome.report.remapped_ids)
                .ok_or(MergeDecline::SlotUnavailable)?;
        }
        // The file and the tab's record agree again. Recording clears the mark;
        // a file that changed again meanwhile is recorded `Stale` (the Save
        // prompt asks), and its base is simply never paired.
        self.record_baseline_after_load(path, path, Some(current), false, Some(theirs_hash));
        self.disk_baselines
            .bases
            .set(path, theirs_base, theirs_hash);
        self.disk_baselines.external.clear(path);
        Ok(MergeSummary::of(&outcome.report, document_changed))
    }

    /// Parse `path` as a reload would. `current` is the state the caller
    /// judged; a file that differs from it before or after the read is still
    /// being written.
    fn load_theirs(
        &mut self,
        path: &Path,
        current: DiskFingerprint,
    ) -> Result<
        (
            jian_ops_schema::PenDocument,
            op_host_services::content_hash::ContentHash,
        ),
        MergeDecline,
    > {
        if DiskFingerprint::capture(path).ok() != Some(current) {
            return Err(MergeDecline::FileMoved);
        }
        let locale = self.host.editor_state().editor_ui.locale;
        let (loaded, _thumbs) = op_host_native::widget_host::capture_loaded_thumbnails(|| {
            load_editor_state_with_report(path, locale)
        });
        crate::heap_pressure::schedule_relief("auto merge parse");
        let LoadedEditorState {
            state,
            report,
            content_hash,
        } = loaded.map_err(|error| MergeDecline::TheirsUnparsable(error.to_string()))?;
        if report.needs_schema_upgrade() {
            return Err(MergeDecline::NeedsSchemaUpgrade);
        }
        let hash = content_hash.ok_or(MergeDecline::NoContentHash)?;
        if DiskFingerprint::capture(path).ok() != Some(current) {
            return Err(MergeDecline::FileMoved);
        }
        let EditorState { doc, .. } = state;
        Ok((doc, hash))
    }

    /// Read the state of the tab at `index`, on screen or parked.
    fn read_tab_document<R>(
        &mut self,
        index: usize,
        read: impl FnOnce(&EditorState) -> R,
    ) -> Option<R> {
        if index == self.documents.active_index() {
            return Some(read(self.host.editor_state()));
        }
        let mut parked = self.documents.take_parked(index)?;
        let result = self
            .host
            .read_parked_document(&mut parked, |host| read(host.editor_state()));
        self.documents.restore_parked(index, parked);
        Some(result)
    }

    fn install_merged_document(
        &mut self,
        index: usize,
        merged: jian_ops_schema::PenDocument,
        remapped_ids: &[(String, String)],
    ) -> Option<()> {
        if index == self.documents.active_index() {
            self.host.merge_document_in_place(merged, remapped_ids);
        } else {
            let mut parked = self.documents.take_parked(index)?;
            parked.merge_document_in_place(merged, remapped_ids);
            self.documents.restore_parked(index, parked);
        }
        self.publish_document_tabs();
        self.host.mark_editor_state_dirty();
        self.request_redraw(true);
        Some(())
    }

    /// Tell the user a merge happened (and what it kept of theirs).
    pub(crate) fn toast_merged_from_disk(&mut self, summary: &MergeSummary) {
        let now_ms = self.host.now_ms();
        self.host.editor_state_mut().editor_ui.show_toast(
            "dialog.mergedFromDisk",
            vec![
                ("added".to_string(), summary.added.to_string()),
                ("updated".to_string(), summary.updated.to_string()),
                ("conflicts".to_string(), summary.conflicts.to_string()),
            ],
            EditorToastLevel::Info,
            now_ms,
        );
        self.host.mark_editor_state_dirty();
    }

    /// A merge's undo step was undone: the tab holds MINE-before-merge while
    /// its baseline names THEIRS, so a Save would silently overwrite THEIRS.
    /// Stop vouching for the file (the next Save asks) and drop its base.
    pub(crate) fn guard_merge_undo(&mut self) {
        let mut undone = Vec::new();
        for (index, path) in self.documents.slot_paths().into_iter().enumerate() {
            let flagged = if index == self.documents.active_index() {
                self.host.editor_state_mut().take_merge_undone()
            } else {
                self.documents
                    .slot_mut(index)
                    .and_then(|slot| slot.parked.as_mut())
                    .is_some_and(|parked| parked.scope_mut().take_merge_undone())
            };
            if let (true, Some(path)) = (flagged, path) {
                undone.push(path);
            }
        }
        for path in undone {
            eprintln!(
                "[merge] the merge of {} was undone: the next save asks first",
                path.display()
            );
            self.disk_baselines.mark_stale(&path);
            self.disk_baselines.bases.forget(&path);
            self.disk_baselines.external.clear(&path);
            self.publish_document_tabs();
        }
    }
}
