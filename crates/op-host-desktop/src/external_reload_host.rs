//! Load a tab's file from disk into the tab it belongs to (the document on
//! screen or a parked one), keeping its view. Used when the file changed behind
//! a clean document, and when the user keeps their version as a copy and takes
//! the disk version.

use op_host_services::disk_fingerprint::DiskFingerprint;
use op_host_services::doc_io::{load_editor_state_with_report, LoadedEditorState};

use crate::DesktopApp;

/// How a reload ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ReloadOutcome {
    Reloaded,
    /// The document was left exactly as it was.
    Failed(String),
}

impl DesktopApp {
    /// Replace the document in slot `index` with a fresh read of its file.
    ///
    /// The caller has decided this is safe (nothing unsaved, or the user's
    /// version already kept). Kept: viewport, page, surviving selection, chrome
    /// and chat. Reset: undo history (see `adopt_reloaded_document`). The disk
    /// baseline becomes what was read, and a "changed on disk" mark is cleared.
    /// The read and parse run on the UI thread, like a Git reload.
    pub(crate) fn reload_document_from_disk(&mut self, index: usize) -> ReloadOutcome {
        self.sync_active_slot();
        let Some(path) = self.documents.slot_paths().get(index).cloned().flatten() else {
            return ReloadOutcome::Failed("the tab has no file".to_string());
        };
        // Observed before the read: a write after this reads as a difference.
        let before = DiskFingerprint::capture(&path).ok();
        let locale = self.host.editor_state().editor_ui.locale;
        let (loaded, thumbs) = op_host_native::widget_host::capture_loaded_thumbnails(|| {
            load_editor_state_with_report(&path, locale)
        });
        crate::heap_pressure::schedule_relief("document reload parse");
        let LoadedEditorState {
            state,
            report,
            content_hash,
        } = match loaded {
            Ok(loaded) => loaded,
            Err(error) => return ReloadOutcome::Failed(error.to_string()),
        };
        if report.needs_schema_upgrade() {
            // Opening such a file asks the user about an upgrade; a silent
            // reload must not decide that for them.
            return ReloadOutcome::Failed(
                "the file uses an older schema: open it from the Projects dock".to_string(),
            );
        }
        if index == self.documents.active_index() {
            self.host.reload_document_in_place(state, thumbs);
        } else {
            let Some(mut parked) = self.documents.take_parked(index) else {
                return ReloadOutcome::Failed("the document is not available".to_string());
            };
            parked.reload_document_in_place(state, thumbs);
            self.documents.restore_parked(index, parked);
        }
        self.record_baseline_after_load(&path, &path, before, false, content_hash);
        self.disk_baselines.external.clear(&path);
        self.publish_document_tabs();
        self.host.mark_editor_state_dirty();
        self.request_redraw(true);
        ReloadOutcome::Reloaded
    }
}
