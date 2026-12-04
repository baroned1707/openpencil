//! `codegen_export` names the nodes whose `bindings` it dropped.

use std::collections::BTreeMap;

use op_editor_core::EditorState;
use serde_json::{json, Value};

use super::codegen_export_tool::codegen_export_snapshot;
use super::{McpTool, ToolOutcome};

fn state_of(pages: Value) -> EditorState {
    let doc = jian_ops_schema::load_str(&json!({ "version": "1.0.0", "pages": pages }).to_string())
        .expect("fixture")
        .value;
    EditorState::from_document(doc)
}

fn export(state: &EditorState, pairs: &[(&str, &str)]) -> Value {
    let args: BTreeMap<String, String> = pairs
        .iter()
        .map(|(key, value)| ((*key).to_string(), (*value).to_string()))
        .collect();
    match codegen_export_snapshot(state).call(&args) {
        ToolOutcome::OkJson(text) => serde_json::from_str(&text).expect("json result"),
        other => panic!("expected OkJson, got {other:?}"),
    }
}

fn scrolling_hero() -> Value {
    json!([{ "id": "p1", "name": "Page", "children": [
        { "type": "frame", "id": "hero", "name": "Hero", "width": 320, "height": 200,
          "bindings": { "opacity": "$scroll.progress" },
          "children": [
            { "type": "text", "id": "title", "content": "Hi",
              "bindings": { "y": "$scroll.progress * 40", "opacity": "$scroll.progress" } }
          ] },
        { "type": "frame", "id": "plain", "name": "Plain", "width": 100, "height": 40 }
    ]}])
}

/// Invariant: every exported node with bindings is named, in document order,
/// with its sorted binding keys and the sentence that bindings are not
/// exported yet.
#[test]
fn nodes_with_bindings_are_named_in_the_warnings() {
    let out = export(&state_of(scrolling_hero()), &[("pageId", "p1")]);
    assert_eq!(
        out["warnings"],
        json!([
            "node hero 'Hero': bindings (opacity) were dropped; bindings are not exported yet",
            "node title: bindings (opacity, y) were dropped; bindings are not exported yet"
        ])
    );
}

/// Invariant: only exported nodes are named; a node outside the selection is
/// not.
#[test]
fn nodes_outside_the_selection_are_not_named() {
    let out = export(&state_of(scrolling_hero()), &[("nodeIds", "plain")]);
    assert!(out.get("warnings").is_none(), "{out}");
}

/// Invariant: no bindings, no `warnings` key: the result keeps its shape.
#[test]
fn a_document_without_bindings_has_no_warnings_key() {
    let state = state_of(json!([{ "id": "p1", "name": "Page", "children": [
        { "type": "frame", "id": "plain", "name": "Plain", "width": 100, "height": 40,
          "bindings": {} }
    ]}]));
    let out = export(&state, &[]);
    let keys: Vec<&str> = out
        .as_object()
        .expect("object")
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(keys, ["framework", "nodeCount", "code", "files"]);
}

/// Invariant: the master an exported instance points at is exported too, so
/// its bindings are named.
#[test]
fn bindings_on_an_exported_master_are_named() {
    let state = state_of(json!([
        { "id": "p1", "name": "Page", "children": [
            { "type": "ref", "id": "use", "ref": "btn" }
        ]},
        { "id": "p2", "name": "Components", "children": [
            { "type": "frame", "id": "btn", "name": "Button", "reusable": true,
              "bindings": { "opacity": "$scroll.progress" } }
        ]}
    ]));
    let out = export(&state, &[("nodeIds", "use")]);
    assert_eq!(
        out["warnings"],
        json!([
            "node btn 'Button': bindings (opacity) were dropped; bindings are not exported yet"
        ])
    );
}

/// Invariant: the list is capped and says how many more there were.
#[test]
fn the_warning_list_is_capped_with_a_count_line() {
    let children: Vec<Value> = (0..23)
        .map(|index| {
            json!({ "type": "frame", "id": format!("f{index}"), "width": 10, "height": 10,
                    "bindings": { "opacity": "$scroll.progress" } })
        })
        .collect();
    let state = state_of(json!([{ "id": "p1", "name": "Page", "children": children }]));
    let warnings = export(&state, &[("framework", "react")])["warnings"].clone();
    let warnings = warnings.as_array().expect("warnings");
    assert_eq!(warnings.len(), 21);
    assert_eq!(
        warnings[20],
        json!("and 3 more nodes with bindings; bindings are not exported yet")
    );
}

fn master_with_bindings() -> EditorState {
    state_of(json!([
        { "id": "p1", "name": "Page", "children": [
            { "type": "ref", "id": "use", "ref": "btn" }
        ]},
        { "id": "p2", "name": "Components", "children": [
            { "type": "frame", "id": "btn", "name": "Button", "reusable": true,
              "bindings": { "opacity": "$scroll.progress" } }
        ]}
    ]))
}

/// Invariant: the variable table has no node code, so it never warns, even
/// for a node that carries bindings.
#[test]
fn css_variables_never_warns() {
    let out = export(
        &state_of(scrolling_hero()),
        &[("framework", "css-variables"), ("pageId", "p1")],
    );
    assert!(out.get("warnings").is_none(), "{out}");
}

/// Invariant: only react-tailwind exports the masters an instance points at,
/// so another framework does not warn about a master it never emits.
#[test]
fn a_framework_that_skips_masters_does_not_warn_about_them() {
    let out = export(
        &master_with_bindings(),
        &[("framework", "react"), ("nodeIds", "use")],
    );
    assert!(out.get("warnings").is_none(), "{out}");
}
