//! "Keep my version as a copy, then load the disk version into this tab": the
//! answer that loses nothing when a tab's own file changed behind the editor.

use std::path::Path;

use op_editor_core::editor_toast::EditorToastLevel;
use op_host_services::doc_io::version_backup::{with_origin, WrittenBy};

use crate::disk_baseline_host::external_reload_host::ReloadOutcome;
use crate::DesktopApp;

impl DesktopApp {
    /// Write what is on screen to `copy` (a name nothing uses, beside `path`),
    /// then replace the tab's document with the file at `path`. `true` when
    /// both happened. If the copy cannot be written, or the disk version cannot
    /// be loaded, the user is told and the document stays exactly as it was
    /// (a copy that was already written stays too).
    pub(super) fn keep_mine_as_copy_and_reload(&mut self, path: &Path, copy: &Path) -> bool {
        // Synchronous: the copy must exist before the document is replaced.
        let written = with_origin(WrittenBy::SaveAs, || {
            op_host_services::doc_io::save_to_path(self.host.editor_state(), copy)
        });
        if let Err(error) = written {
            eprintln!(
                "[save] keeping a copy at {} failed: {error}",
                copy.display()
            );
            crate::persistence::show_error_dialog_public(
                &self.host,
                op_host_services::doc_io::ErrorKind::Save,
                Some(copy),
                &error.to_string(),
            );
            return false;
        }
        let index = self.documents.active_index();
        match self.reload_document_from_disk(index) {
            ReloadOutcome::Reloaded => {
                // A file this app just created: the dock lists it soon.
                self.rescan_after_own_operation();
                self.toast_kept_copy_and_reloaded(path, copy);
                true
            }
            ReloadOutcome::Failed(reason) => {
                eprintln!("[save] reloading {} failed: {reason}", path.display());
                crate::persistence::show_error_dialog_public(
                    &self.host,
                    op_host_services::doc_io::ErrorKind::Open,
                    Some(path),
                    &reason,
                );
                false
            }
        }
    }

    fn toast_kept_copy_and_reloaded(&mut self, path: &Path, copy: &Path) {
        let name_of = |path: &Path| {
            path.file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.display().to_string())
        };
        let now_ms = self.host.now_ms();
        self.host.editor_state_mut().editor_ui.show_toast(
            "dialog.keptCopyAndReloaded",
            vec![
                ("name".to_string(), name_of(path)),
                ("copy".to_string(), name_of(copy)),
            ],
            EditorToastLevel::Warn,
            now_ms,
        );
        self.host.mark_editor_state_dirty();
    }
}
