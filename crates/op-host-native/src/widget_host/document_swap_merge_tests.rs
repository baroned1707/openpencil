//! A merged document keeps what the user is looking at, stays dirty, gets a
//! new epoch, and never lets the node id counter fall below an id it holds.

use super::*;
use op_editor_core::{NodeId, SelectionState};

fn state_with_ids(ids: &[&str]) -> op_editor_core::EditorState {
    let frames: Vec<String> = ids
        .iter()
        .map(|id| {
            format!(
                r##"{{"type":"frame","id":"{id}","name":"{id}","x":0,"y":0,"width":400,"height":300,"children":[]}}"##
            )
        })
        .collect();
    let src = format!(
        r##"{{"version":"{}","children":[{}]}}"##,
        env!("CARGO_PKG_VERSION"),
        frames.join(",")
    );
    let doc = jian_ops_schema::load_str(&src)
        .expect("fixture parses")
        .value;
    op_editor_core::EditorState::from_document(doc)
}

fn root_ids(state: &op_editor_core::EditorState) -> Vec<String> {
    use op_editor_core::PenNodeExt;
    state
        .doc
        .children
        .iter()
        .map(|node| node.id_str().to_string())
        .collect()
}

#[test]
fn the_on_screen_document_merges_in_place_and_resumes_the_id_counter() {
    let mut host = WidgetHostNative::new();
    assert!(host.swap_document(&mut ParkedDocument::from_state(
        state_with_ids(&["n5", "n6"]),
        Default::default()
    )));
    {
        let state = host.editor_state_mut();
        state.selection = SelectionState {
            anchor: NodeId::new("n6"),
            set: vec![NodeId::new("n5"), NodeId::new("n6")],
        };
        state.viewport.pan_x = 12.0;
        state.mark_document_changed();
    }
    let epoch = host.document_epoch();
    let merged = state_with_ids(&["n5", "n900"]).doc;

    host.merge_document_in_place(merged, &[]);

    let state = host.editor_state();
    assert_eq!(root_ids(state), vec!["n5", "n900"]);
    assert!(state.is_dirty());
    assert_eq!(state.viewport.pan_x, 12.0);
    assert_eq!(state.selection.set, vec![NodeId::new("n5")]);
    assert_ne!(host.document_epoch(), epoch);
    assert!(
        host.next_node_id >= 901,
        "the next new node id must clear n900, got {}",
        host.next_node_id
    );
    // A node created now (grouping the two roots) gets an id nothing holds.
    host.editor_state.selection = SelectionState {
        anchor: NodeId::new("n900"),
        set: vec![NodeId::new("n5"), NodeId::new("n900")],
    };
    let group = host
        .editor_state
        .group_selected(&mut host.next_node_id)
        .expect("the two roots can be grouped");
    assert!(
        !["n5", "n900"].contains(&group.as_str()),
        "the new id {} collides with a merged node",
        group.as_str()
    );
}

#[test]
fn a_parked_document_merges_without_touching_the_one_on_screen() {
    let mut host = WidgetHostNative::new();
    assert!(host.swap_document(&mut ParkedDocument::from_state(
        state_with_ids(&["screen"]),
        Default::default()
    )));
    let mut parked = ParkedDocument::from_state(state_with_ids(&["a", "b"]), Default::default());
    host.with_parked_document(&mut parked, |lens| {
        lens.editor_state_mut().mark_document_changed();
    })
    .expect("lens");
    let on_screen = format!("{:?}", host.editor_state());
    let screen_epoch = host.document_epoch();
    let parked_epoch = parked.epoch();

    parked.merge_document_in_place(state_with_ids(&["a", "n700"]).doc, &[]);

    assert_eq!(format!("{:?}", host.editor_state()), on_screen);
    assert_eq!(host.document_epoch(), screen_epoch);
    assert_ne!(parked.epoch(), parked_epoch);
    let (ids, dirty, counter) = host
        .with_parked_document(&mut parked, |lens| {
            (
                root_ids(lens.editor_state()),
                lens.editor_state().is_dirty(),
                lens.next_node_id,
            )
        })
        .expect("lens");
    assert_eq!(ids, vec!["a", "n700"]);
    assert!(dirty, "a merge leaves the parked document unsaved");
    assert!(counter >= 701, "got {counter}");
}
