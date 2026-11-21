//! A document reloaded from its changed file keeps what the user is looking
//! at (viewport, page, surviving selection) and nothing else of the old content.

use super::*;
use op_editor_core::{NodeId, SelectionState};

fn state_with_frames(ids: &[&str]) -> op_editor_core::EditorState {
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

fn frame_ids(state: &op_editor_core::EditorState) -> Vec<String> {
    use op_editor_core::PenNodeExt;
    state
        .doc
        .children
        .iter()
        .map(|node| node.id_str().to_string())
        .collect()
}

fn select(state: &mut op_editor_core::EditorState, ids: &[&str]) {
    state.selection = SelectionState {
        anchor: NodeId::new(ids[ids.len() - 1]),
        set: ids.iter().map(|id| NodeId::new(*id)).collect(),
    };
}

#[test]
fn the_on_screen_document_keeps_its_view_and_surviving_selection() {
    let mut host = WidgetHostNative::new();
    assert!(host.swap_document(&mut ParkedDocument::from_state(
        state_with_frames(&["keep", "gone"]),
        Default::default()
    )));
    {
        let state = host.editor_state_mut();
        select(state, &["keep", "gone"]);
        state.viewport.pan_x = 123.0;
        state.viewport.zoom = 2.5;
        state.mark_document_changed();
    }
    let epoch_before = host.document_epoch();

    host.reload_document_in_place(state_with_frames(&["keep", "new"]), Default::default());

    let state = host.editor_state();
    assert_eq!(frame_ids(state), vec!["keep", "new"], "the new content");
    assert!(!state.is_dirty(), "a reload leaves the document clean");
    assert_eq!(state.viewport.pan_x, 123.0, "viewport kept");
    assert_eq!(state.viewport.zoom, 2.5);
    assert_eq!(state.selection.set, vec![NodeId::new("keep")]);
    assert_eq!(state.selection.anchor, NodeId::new("keep"));
    assert_ne!(host.document_epoch(), epoch_before, "async work is dropped");

    // The previous content is one Cmd+Z away, and then reads as unsaved.
    assert!(host.editor_state_mut().undo(), "the reload is an undo step");
    let state = host.editor_state();
    assert_eq!(frame_ids(state), vec!["keep", "gone"]);
    assert!(
        state.is_dirty(),
        "the restored version differs from the file"
    );
}

#[test]
fn a_parked_document_is_reloaded_without_touching_the_one_on_screen() {
    let mut host = WidgetHostNative::new();
    assert!(host.swap_document(&mut ParkedDocument::from_state(
        state_with_frames(&["screen"]),
        Default::default()
    )));
    let mut parked = ParkedDocument::from_state(state_with_frames(&["a", "b"]), Default::default());
    // Give the parked document a view of its own through the lens.
    host.with_parked_document(&mut parked, |lens| {
        select(lens.editor_state_mut(), &["a", "b"]);
        lens.editor_state_mut().viewport.pan_y = 77.0;
    })
    .expect("lens");
    let on_screen = format!("{:?}", host.editor_state());
    let epoch_before = parked.epoch();
    let screen_epoch = host.document_epoch();

    parked.reload_document_in_place(state_with_frames(&["a", "c"]), Default::default());

    assert_eq!(
        format!("{:?}", host.editor_state()),
        on_screen,
        "the document on screen is untouched"
    );
    assert_eq!(host.document_epoch(), screen_epoch);
    assert_ne!(parked.epoch(), epoch_before);
    let (state_ids, selection, pan_y, dirty) = host
        .with_parked_document(&mut parked, |lens| {
            let state = lens.editor_state();
            (
                frame_ids(state),
                state.selection.set.clone(),
                state.viewport.pan_y,
                state.is_dirty(),
            )
        })
        .expect("lens");
    assert_eq!(state_ids, vec!["a", "c"]);
    assert_eq!(selection, vec![NodeId::new("a")]);
    assert_eq!(pan_y, 77.0);
    assert!(!dirty);

    // Undo through the lens brings the parked document's previous content back.
    let (restored, dirty_again) = host
        .with_parked_document(&mut parked, |lens| {
            assert!(lens.editor_state_mut().undo(), "the reload is an undo step");
            (
                frame_ids(lens.editor_state()),
                lens.editor_state().is_dirty(),
            )
        })
        .expect("lens");
    assert_eq!(restored, vec!["a", "b"]);
    assert!(dirty_again);
}
