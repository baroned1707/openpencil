//! `snapshot_layout` builds a scene for the page it answers and for no other.

use std::collections::BTreeMap;

use op_editor_core::EditorState;

use crate::read_tools::requested_page_scene;

fn three_page_state(active_page: usize) -> EditorState {
    let mut state = EditorState::from_document(
        jian_ops_schema::load_str(
            r##"{
              "version":"1.0.0",
              "pages":[
                {"id":"p0","name":"Zero","children":[
                  {"type":"rectangle","id":"r0","x":0,"y":0,"width":10,"height":10}]},
                {"id":"p1","name":"One","children":[
                  {"type":"rectangle","id":"r1","x":0,"y":0,"width":10,"height":10}]},
                {"id":"p2","name":"Two","children":[
                  {"type":"rectangle","id":"r2","x":0,"y":0,"width":10,"height":10}]}
              ]
            }"##,
        )
        .expect("fixture parses")
        .value,
    );
    state.ui.active_page_index = active_page;
    state
}

fn args(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(key, value)| ((*key).to_string(), (*value).to_string()))
        .collect()
}

/// Ids of the pages whose scene holds any node.
fn built_pages(scene: &jian_scene::layout_scene::LayoutScene) -> Vec<&str> {
    scene
        .pages
        .iter()
        .filter(|page| !page.children.is_empty())
        .map(|page| page.id.as_str())
        .collect()
}

#[test]
fn the_active_page_is_the_only_page_built_by_default() {
    let state = three_page_state(1);
    let (index, _, scene) = requested_page_scene(&state, &args(&[])).expect("page resolves");
    assert_eq!(index, 1);
    assert_eq!(built_pages(&scene), ["p1"]);
}

#[test]
fn a_page_id_builds_that_page_and_no_other() {
    let state = three_page_state(1);
    let (index, _, scene) =
        requested_page_scene(&state, &args(&[("pageId", "p2")])).expect("page resolves");
    assert_eq!(index, 2);
    assert_eq!(built_pages(&scene), ["p2"]);
}

#[test]
fn an_unknown_page_id_builds_nothing() {
    let state = three_page_state(0);
    assert!(requested_page_scene(&state, &args(&[("pageId", "nope")])).is_err());
}
