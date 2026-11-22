//! Installing the result of a three-way merge between the live document and a
//! file that changed on disk (`op_opmerge::typed`), as ONE undo step.
//!
//! The merged document replaces the live one while the user keeps what they
//! are looking at: viewport, tool, chrome, the shown page (by index) and the
//! selection that still exists. Unlike a clean reload this is not a fresh read
//! of the file: the document stays dirty (its content is the merge of the
//! file and unsaved work), and the document generation is unchanged so a save
//! acknowledgement keeps its meaning.
//!
//! Cmd+Z takes the merge back and returns the document as it was before the
//! merge, which is NOT what the file holds. The host must then stop trusting
//! its record of the file; [`EditorState::take_merge_undone`] tells it.

use std::collections::HashSet;

use jian_ops_schema::PenDocument;

use crate::components::ComponentLibrary;
use crate::document_install::reconcile_active_theme;
use crate::instance_child_override::split_instance_child_anchor;
use crate::node_id::NodeId;
use crate::selection::SelectionState;
use crate::state::{drop_document_after_replace, EditorState};

/// Remembers the undo step of the latest merge, so undoing it can be noticed.
#[derive(Debug, Clone, Default)]
pub(crate) struct MergeUndoGuard {
    /// The revision of the document as it was right before the merge: the
    /// snapshot the merge pushed onto the undo stack carries it.
    pre_merge_revision: Option<u64>,
    /// The merge step was popped by an undo and not yet reported.
    undone: bool,
}

impl MergeUndoGuard {
    fn arm(&mut self, pre_merge_revision: u64) {
        self.pre_merge_revision = Some(pre_merge_revision);
        self.undone = false;
    }

    /// Whether the merge step was undone since this was last asked; asking
    /// clears it.
    pub(crate) fn take_undone(&mut self) -> bool {
        std::mem::take(&mut self.undone)
    }

    /// An undo popped the snapshot with revision `popped`.
    pub(crate) fn note_undo(&mut self, popped: u64) {
        if self.pre_merge_revision == Some(popped) {
            self.pre_merge_revision = None;
            self.undone = true;
        }
    }
}

impl EditorState {
    /// Install `merged` as the live document, recording the document it
    /// replaces as one undo step (redo is cleared, earlier undo steps stay).
    ///
    /// `remapped_ids` is the merge report's `(old id, new id)` list: MINE nodes
    /// whose id THEIRS also used for a different node. The selection and the
    /// instance-child ids (`<ref>__<child>`) in it follow the new ids.
    ///
    /// Kept: viewport, tool, chrome, the shown page index (clamped), the
    /// selected nodes that still exist, the active theme where it still exists.
    /// Reset: drafts and hover state keyed by node ids, the codegen cache,
    /// agent generation ownership. The document is dirty afterwards.
    pub fn install_merged_document(
        &mut self,
        merged: PenDocument,
        remapped_ids: &[(String, String)],
    ) {
        let replaced = self.snapshot_for_history();
        let pre_merge_revision = replaced.revision;
        let selection = std::mem::take(&mut self.selection);
        self.components = ComponentLibrary::from_document(&merged);
        let old_doc = std::mem::replace(&mut self.doc, merged);
        let active_theme = reconcile_active_theme(&self.doc, &self.ui.variables.active_theme);
        self.clear_document_drafts(active_theme);
        self.editor_ui.clear_document_derived();
        self.codegen.reset_for_document_replacement();
        self.app_state_owner.clear();
        self.instance_write_virtual_anchor = None;
        let page_count = self.doc.pages.as_ref().map_or(1, Vec::len).max(1);
        self.ui.active_page_index = self.ui.active_page_index.min(page_count - 1);
        self.selection = surviving_selection(&self.doc, selection, remapped_ids);
        remap_variable_caches(self, remapped_ids);
        // Pushes the replaced state, clears redo and allocates a new revision.
        self.history_push_past(replaced);
        self.history.merge_guard.arm(pre_merge_revision);
        self.sync_dirty_flag();
        drop_document_after_replace(old_doc);
    }

    /// Whether the merge step was undone since this was last asked. Reading it
    /// clears it. The document then holds what it held before the merge, which
    /// differs from the file the merge took in.
    pub fn take_merge_undone(&mut self) -> bool {
        self.history.merge_guard.take_undone()
    }
}

/// `id` after the merge renamed MINE's nodes. An instance child
/// (`<ref>__<child>`) follows a renamed `<ref>`.
fn remapped(id: &str, remapped_ids: &[(String, String)]) -> String {
    for (old, new) in remapped_ids {
        if id == old {
            return new.clone();
        }
        if let Some(rest) = id.strip_prefix(old.as_str()) {
            if let Some(child) = rest.strip_prefix("__") {
                return format!("{new}__{child}");
            }
        }
    }
    id.to_string()
}

#[cfg(test)]
pub(crate) fn remapped_for_tests(id: &str, remapped_ids: &[(String, String)]) -> String {
    remapped(id, remapped_ids)
}

fn document_contains(doc: &PenDocument, id: &NodeId) -> bool {
    crate::walkers::contains_node(&doc.children, id)
        || doc.pages.as_ref().is_some_and(|pages| {
            pages
                .iter()
                .any(|page| crate::walkers::contains_node(&page.children, id))
        })
}

fn surviving_selection(
    doc: &PenDocument,
    selection: SelectionState,
    remapped_ids: &[(String, String)],
) -> SelectionState {
    let mut seen = HashSet::new();
    let set: Vec<NodeId> = selection
        .set
        .iter()
        .map(|id| NodeId::new(remapped(id.as_str(), remapped_ids)))
        .filter(|id| document_contains(doc, id) || split_instance_child_anchor(id, doc).is_some())
        .filter(|id| seen.insert(id.clone()))
        .collect();
    SelectionState {
        anchor: set.last().cloned().unwrap_or_default(),
        set,
    }
}

fn remap_variable_caches(state: &mut EditorState, remapped_ids: &[(String, String)]) {
    if remapped_ids.is_empty() {
        return;
    }
    let variables = &mut state.ui.variables;
    for cache in [&mut variables.fill_refs, &mut variables.stroke_refs] {
        let moved: Vec<(NodeId, String)> = std::mem::take(cache).into_iter().collect();
        for (id, name) in moved {
            cache.insert(NodeId::new(remapped(id.as_str(), remapped_ids)), name);
        }
    }
}
