//! The BASE of a three-way merge: the document exactly as the editor last READ
//! from, or WROTE to, a file, kept in memory per open file-bound tab.
//!
//! A base is only worth anything while it is the document of the bytes the disk
//! baseline vouches for, so each one carries the content hash it belongs to and
//! is used only while that hash equals `DiskBaseline::content` ([`DiskBases::paired`]).
//! A base that stopped pairing is dropped, never trusted.
//!
//! WHERE it comes from:
//! * a Cmd+S that was acknowledged: the very `SharedDoc` the worker wrote
//!   ([`DiskBases::note_written`]). It shares its top-level nodes with undo
//!   history, so it costs only what changed;
//! * everything else (open, reload, git reload, autosave / MCP in-place save):
//!   a clean tab's document IS what the baseline hash names, so the sweep takes
//!   one copy of it ([`DesktopApp::refresh_disk_bases`]). A full copy: the live
//!   document is not `Arc`-shared, so this is the one place memory doubles for
//!   a tab, once, until its next Cmd+S replaces the base.
//!
//! After an app restart the recovery manifest holds a base FINGERPRINT and hash
//! but not the document. When the file still holds exactly those bytes (the
//! restore's `continuation`) the file IS the base, and the restore parses it
//! once more ([`DesktopApp::adopt_file_as_base`]: one extra parse per restored
//! dirty tab, ~0.5 s and ~90 MiB for a 19.8 MB document). A restored tab whose
//! file differs has no base and keeps today's 'changed on disk' mark + prompt.
//!
//! Closing the tab drops the base (the disk-baseline sweep forgets every path no
//! tab holds); a rename moves it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use op_editor_core::SharedDoc;
use op_host_services::content_hash::ContentHash;
use op_host_services::disk_fingerprint::DiskBaseline;

use crate::DesktopApp;

struct DiskBase {
    doc: SharedDoc,
    /// SHA-256 of the file bytes `doc` is the parse of.
    content: ContentHash,
}

/// The base of every open file, by path.
#[derive(Default)]
pub(crate) struct DiskBases {
    entries: HashMap<PathBuf, DiskBase>,
}

impl DiskBases {
    /// The base of `path`, if it belongs to the bytes `baseline` vouches for.
    pub(crate) fn paired(&self, path: &Path, baseline: &DiskBaseline) -> Option<&SharedDoc> {
        let content = baseline.content?;
        self.entries
            .get(path)
            .filter(|base| base.content == content)
            .map(|base| &base.doc)
    }

    /// Cmd+S wrote `written` to `path` and the writer observed `baseline`.
    pub(crate) fn note_written(
        &mut self,
        path: &Path,
        baseline: &DiskBaseline,
        written: Option<SharedDoc>,
    ) {
        match (
            baseline.is_known().then_some(baseline.content).flatten(),
            written,
        ) {
            (Some(content), Some(doc)) => self.set(path, doc, content),
            _ => self.forget(path),
        }
    }

    pub(crate) fn set(&mut self, path: &Path, doc: SharedDoc, content: ContentHash) {
        self.entries
            .insert(path.to_path_buf(), DiskBase { doc, content });
    }

    pub(crate) fn forget(&mut self, path: &Path) {
        self.entries.remove(path);
    }

    /// Drop the bases of files no tab holds any more.
    pub(crate) fn retain_open(&mut self, open: &[PathBuf]) {
        self.entries.retain(|path, _| open.contains(path));
    }

    /// A tab's file was renamed: the same file, so the same base.
    pub(crate) fn rename(&mut self, from: &Path, to: &Path) {
        if let Some(base) = self.entries.remove(from) {
            self.entries.insert(to.to_path_buf(), base);
        }
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }
}

impl DesktopApp {
    /// Give every clean, file-bound tab whose base is missing or no longer
    /// pairs with its disk baseline a fresh base, and drop the unusable ones.
    /// A frame in which every tab already has its base does only map lookups.
    pub(crate) fn refresh_disk_bases(&mut self) {
        let active = self.documents.active_index();
        for (index, path) in self.documents.slot_paths().into_iter().enumerate() {
            let Some(path) = path else { continue };
            let baseline = self
                .disk_baselines
                .get(&path)
                .filter(|baseline| baseline.is_known() && baseline.content.is_some());
            let Some(baseline) = baseline else {
                self.disk_baselines.bases.forget(&path);
                continue;
            };
            if self.disk_baselines.bases.paired(&path, &baseline).is_some() {
                continue;
            }
            self.disk_baselines.bases.forget(&path);
            // A dirty tab no longer IS the bytes of its baseline, and a save in
            // flight is about to supply the exact document it writes.
            if self.documents.is_dirty(index, self.document_is_dirty())
                || self.save_session.targets_path(&path)
            {
                continue;
            }
            let (Some(content), Some(doc)) =
                (baseline.content, self.capture_clean_document(index, active))
            else {
                continue;
            };
            self.disk_baselines.bases.set(&path, doc, content);
        }
    }

    /// The file at `path` holds exactly the bytes `baseline` names (a recovered
    /// tab's file that did not change): parse it and keep it as the base. Does
    /// nothing unless the parse hashes to `baseline`'s hash.
    pub(crate) fn adopt_file_as_base(&mut self, path: &Path, baseline: &DiskBaseline) {
        let Some(expected) = baseline.content else {
            return;
        };
        let locale = self.host.editor_state().editor_ui.locale;
        let (loaded, _thumbs) = op_host_native::widget_host::capture_loaded_thumbnails(|| {
            op_host_services::doc_io::load_editor_state_with_report(path, locale)
        });
        let Ok(loaded) = loaded else { return };
        if loaded.content_hash != Some(expected) || loaded.report.needs_schema_upgrade() {
            return;
        }
        let doc = SharedDoc::capture(&loaded.state.doc, None);
        self.disk_baselines.bases.set(path, doc, expected);
    }

    fn capture_clean_document(&self, index: usize, active: usize) -> Option<SharedDoc> {
        if index == active {
            return Some(SharedDoc::capture(&self.host.editor_state().doc, None));
        }
        let parked = self.documents.parked_document(index)?;
        Some(SharedDoc::capture(parked.scope().doc(), None))
    }
}
