//! `EditorState::install_merged_document`: one undo step of the same document,
//! the view and surviving selection kept, the merge's undo noticed.

use crate::node_id::NodeId;
use crate::pen_node_ext::PenNodeExt;
use crate::selection::SelectionState;
use crate::state::EditorState;
use crate::test_support::{rect, state_with};

fn root_ids(state: &EditorState) -> Vec<String> {
    state
        .doc
        .children
        .iter()
        .map(|node| node.id_str().to_string())
        .collect()
}

fn select(state: &mut EditorState, ids: &[&str]) {
    state.selection = SelectionState {
        anchor: NodeId::new(ids[ids.len() - 1]),
        set: ids.iter().map(|id| NodeId::new(*id)).collect(),
    };
}

/// A dirty document with a selection and a view, and a merged document that
/// drops `gone`, keeps `keep` and adds `new`.
fn merged_state() -> EditorState {
    let mut state = state_with(vec![
        rect("keep", "Keep", 0.0, 0.0, 10.0, 10.0),
        rect("gone", "Gone", 20.0, 0.0, 10.0, 10.0),
    ]);
    state.mark_saved_revision();
    state.commit_history();
    state
        .doc
        .children
        .push(rect("mine", "Mine", 0.0, 40.0, 5.0, 5.0));
    state.mark_document_changed();
    select(&mut state, &["keep", "gone", "mine"]);
    state.viewport.pan_x = 77.0;
    state.viewport.zoom = 2.0;
    state
}

fn merged_document() -> jian_ops_schema::PenDocument {
    let mut doc = merged_state().doc;
    doc.children.retain(|node| node.id_str() != "gone");
    doc.children.push(rect("new", "New", 0.0, 80.0, 5.0, 5.0));
    doc
}

#[test]
fn a_merge_is_one_undo_step_that_keeps_the_view_and_the_dirty_state() {
    let mut state = merged_state();
    let generation = state.document_generation();
    let undo_depth = state.history.past.len();

    state.install_merged_document(merged_document(), &[]);

    assert_eq!(root_ids(&state), vec!["keep", "mine", "new"]);
    assert!(state.is_dirty(), "the merged document is still unsaved");
    assert_eq!(state.document_generation(), generation);
    assert_eq!(state.history.past.len(), undo_depth + 1, "exactly one step");
    assert_eq!(state.viewport.pan_x, 77.0);
    assert_eq!(state.viewport.zoom, 2.0);
    assert_eq!(
        state.selection.set,
        vec![NodeId::new("keep"), NodeId::new("mine")],
        "the node THEIRS deleted left the selection"
    );
    assert_eq!(state.selection.anchor, NodeId::new("mine"));

    assert!(state.undo());
    assert_eq!(root_ids(&state), vec!["keep", "gone", "mine"]);
}

#[test]
fn the_selection_follows_a_remapped_id() {
    let mut state = merged_state();
    select(&mut state, &["mine", "mine__label"]);
    let mut merged = merged_document();
    // MINE's `mine` was renamed by the merge.
    for node in merged.children.iter_mut() {
        if node.id_str() == "mine" {
            crate::pen_node_ext::PenNodeExt::base_mut(node).id = "mine-m1".to_string();
        }
    }
    let remap = vec![("mine".to_string(), "mine-m1".to_string())];

    state.install_merged_document(merged, &remap);

    // The plain node follows its new id; `mine__label` is not an instance
    // child of anything in this document, so it is dropped.
    assert_eq!(state.selection.set, vec![NodeId::new("mine-m1")]);
}

#[test]
fn the_shown_page_is_clamped_to_the_merged_pages() {
    let mut state = merged_state();
    state.ui.active_page_index = 3;
    state.install_merged_document(merged_document(), &[]);
    assert_eq!(state.ui.active_page_index, 0);
}

#[test]
fn undoing_the_merge_is_noticed_once_and_other_undos_are_not() {
    let mut state = merged_state();
    state.install_merged_document(merged_document(), &[]);
    assert!(!state.take_merge_undone());

    // An edit after the merge, undone, is not the merge.
    state.commit_history();
    state
        .doc
        .children
        .push(rect("later", "Later", 0.0, 0.0, 1.0, 1.0));
    state.mark_document_changed();
    assert!(state.undo());
    assert!(
        !state.take_merge_undone(),
        "that undo only took back an edit"
    );

    assert!(state.undo(), "now the merge itself");
    assert!(state.take_merge_undone());
    assert!(!state.take_merge_undone(), "reported once");

    // Redo brings the merge back; it is not reported as an undo.
    assert!(state.redo());
    assert!(!state.take_merge_undone());
}

#[test]
fn undoing_past_the_merge_in_one_go_is_noticed() {
    let mut state = merged_state();
    state.install_merged_document(merged_document(), &[]);
    state.commit_history();
    state
        .doc
        .children
        .push(rect("later", "Later", 0.0, 0.0, 1.0, 1.0));
    state.mark_document_changed();
    assert!(state.undo());
    assert!(state.undo());
    assert!(state.undo(), "and one step further back");
    assert!(state.take_merge_undone());
}

#[test]
fn a_whole_document_replace_forgets_the_merge() {
    let mut state = merged_state();
    state.install_merged_document(merged_document(), &[]);
    state.replace_document(merged_document());
    assert!(!state.undo());
    assert!(!state.take_merge_undone());
}

#[test]
fn an_instance_child_id_follows_its_renamed_instance() {
    let remap = vec![("card".to_string(), "card-m1".to_string())];
    assert_eq!(
        super::external_merge::remapped_for_tests("card", &remap),
        "card-m1"
    );
    assert_eq!(
        super::external_merge::remapped_for_tests("card__title", &remap),
        "card-m1__title"
    );
    assert_eq!(
        super::external_merge::remapped_for_tests("cardigan__title", &remap),
        "cardigan__title",
        "only a whole-id prefix counts"
    );
}
