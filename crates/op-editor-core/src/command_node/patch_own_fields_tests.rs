//! `PatchNodeData` for a patch that names neither `children`, `type` nor `id`
//! takes a fast path that never serialises the subtree. It must give the same
//! document as the general path (reached by also naming the node's own id).

use crate::command::EditorCommand;
use crate::node_id::NodeId;
use crate::state::EditorState;
use serde_json::{json, Value};

fn state() -> EditorState {
    let document = json!({"version": "1.0.0", "children": [
        {"type": "frame", "id": "outer", "name": "Outer", "layout": "vertical",
         "width": 200, "height": 200,
         "children": [
            {"type": "text", "id": "label", "content": "Hello", "fontSize": 14},
            {"type": "frame", "id": "inner", "width": 50, "height": 50, "children": []},
            {"type": "frame", "id": "bare", "width": 20, "height": 20}]}]});
    EditorState::from_document(
        jian_ops_schema::load_str(&document.to_string())
            .expect("loads")
            .value,
    )
}

fn patched(id: &str, patch: Value, name_the_id: bool) -> (bool, Value) {
    let mut state = state();
    let mut patch = patch;
    if name_the_id {
        patch["id"] = json!(id);
    }
    let applied = state.apply(EditorCommand::PatchNodeData {
        node_id: NodeId::new(id.to_string()),
        patch_json: patch.to_string(),
        page_id: None,
    });
    (applied, serde_json::to_value(&state.doc).unwrap())
}

/// Invariant: for container and leaf targets, with children omitted or empty,
/// the fast path yields the document the general path yields.
#[test]
fn the_fast_path_matches_the_general_path() {
    for (id, patch) in [
        ("outer", json!({"name": "Renamed", "gap": 12})),
        ("inner", json!({"width": 80})),
        (
            "bare",
            json!({"fill": [{"type": "solid", "color": "#112233"}]}),
        ),
        ("label", json!({"content": "Bye", "fontSize": 20})),
    ] {
        let fast = patched(id, patch.clone(), false);
        let general = patched(id, patch, true);
        assert!(fast.0 && general.0, "{id}");
        assert_eq!(fast.1, general.1, "{id}");
        assert_ne!(
            fast.1,
            serde_json::to_value(&state().doc).unwrap(),
            "{id} changed"
        );
    }
}

/// Invariant: a patch the node type cannot take is refused and leaves the
/// node, its omitted-vs-empty `children` and its subtree exactly as they were.
#[test]
fn a_refused_fast_patch_leaves_the_subtree_untouched() {
    let before = serde_json::to_value(&state().doc).unwrap();
    for id in ["outer", "inner", "bare"] {
        let (applied, after) = patched(id, json!({"width": {"not": "a size"}}), false);
        assert!(!applied, "{id}");
        assert_eq!(after, before, "{id}");
    }
}
