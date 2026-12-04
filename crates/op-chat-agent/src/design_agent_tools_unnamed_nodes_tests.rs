//! Tests for `unnamedNodes`: the nodes a write created without a `name`.

use serde_json::{json, Value};

use super::*;

fn state_of(children: Value) -> EditorState {
    EditorState::from_document(
        serde_json::from_value(json!({ "version": "1.0", "children": children }))
            .expect("document"),
    )
}

fn feedback(before: &EditorState, after: &EditorState, caps: Option<&FeedbackCaps>) -> Value {
    let extras = PostWriteExtras {
        name_snapshot: Some(NodeNameSnapshot::capture(before, 0)),
        ..PostWriteExtras::default()
    };
    Value::Object(post_write_diagnostics(after, extras, caps))
}

fn frame(id: &str, name: Option<&str>) -> Value {
    let mut node = json!({ "type": "frame", "id": id, "width": 100, "height": 40 });
    if let Some(name) = name {
        node["name"] = json!(name);
    }
    node
}

/// Invariant: an unnamed frame the write created is reported by id and kind,
/// with the hint, and named siblings are not.
#[test]
fn a_new_unnamed_frame_is_reported_and_named_ones_are_not() {
    let before = state_of(json!([]));
    let after = state_of(json!([frame("bare", None), frame("hero", Some("Hero"))]));
    let out = feedback(&before, &after, Some(&MCP_FEEDBACK_CAPS));
    assert_eq!(
        out["unnamedNodes"],
        json!(["node bare (frame) has no name"])
    );
    assert!(out["layoutHint"]
        .as_str()
        .expect("hint")
        .contains("name these nodes so the layer tree reads"));
}

/// Invariant: a blank name is no name.
#[test]
fn a_whitespace_name_counts_as_unnamed() {
    let before = state_of(json!([]));
    let after = state_of(json!([frame("blank", Some("  "))]));
    let out = feedback(&before, &after, None);
    assert_eq!(
        out["unnamedNodes"],
        json!(["node blank (frame) has no name"])
    );
}

/// Invariant: nothing unnamed means no key and no hint, byte-identical to a
/// write that never asked for the scan.
#[test]
fn the_key_is_absent_when_every_new_node_is_named() {
    let before = state_of(json!([]));
    let after = state_of(json!([frame("hero", Some("Hero"))]));
    let out = feedback(&before, &after, Some(&MCP_FEEDBACK_CAPS));
    assert_eq!(out, json!({}));
}

/// Invariant: a node that was already on the page unnamed is old news; one
/// whose name this write removed is reported.
#[test]
fn only_nodes_created_or_renamed_by_the_write_are_reported() {
    let before = state_of(json!([
        frame("legacy", None),
        frame("was-named", Some("Card"))
    ]));
    let after = state_of(json!([
        frame("legacy", None),
        frame("was-named", None),
        frame("fresh", None)
    ]));
    let out = feedback(&before, &after, None);
    assert_eq!(
        out["unnamedNodes"],
        json!([
            "node was-named (frame) has no name",
            "node fresh (frame) has no name"
        ])
    );
}

/// Invariant: a text node whose content is its label is never reported; an
/// empty text node is.
#[test]
fn text_with_content_is_its_own_label() {
    let before = state_of(json!([]));
    let after = state_of(json!([{
        "type": "frame", "id": "card", "name": "Card", "width": 100, "height": 40,
        "children": [
            { "type": "text", "id": "label", "content": "Buy now" },
            { "type": "text", "id": "empty", "content": " " }
        ]
    }]));
    let out = feedback(&before, &after, None);
    assert_eq!(
        out["unnamedNodes"],
        json!(["node empty (text) has no name"])
    );
}

/// Invariant: the list is capped like every other key and says so.
#[test]
fn the_list_is_capped_and_marks_the_truncation() {
    let before = state_of(json!([]));
    let many: Vec<Value> = (0..20).map(|i| frame(&format!("f{i}"), None)).collect();
    let after = state_of(Value::Array(many));
    let out = feedback(&before, &after, Some(&MCP_FEEDBACK_CAPS));
    assert_eq!(
        out["unnamedNodes"].as_array().expect("list").len(),
        MCP_FEEDBACK_CAPS.max_items
    );
    assert_eq!(out["diagnosticsTruncated"], json!(true));
}

/// Invariant: without a snapshot (the in-app loop, the eval) the scan does not
/// run, so existing outputs are unchanged.
#[test]
fn without_a_snapshot_nothing_is_reported() {
    let after = state_of(json!([frame("bare", None)]));
    let out = post_write_diagnostics(&after, PostWriteExtras::default(), None);
    assert!(out.is_empty(), "{out:?}");
}

/// Invariant: when the byte budget is tight, the naming lines shrink to one
/// before the hint that explains every other key is dropped.
#[test]
fn a_tight_budget_trims_unnamed_nodes_before_dropping_the_hint() {
    let before = state_of(json!([]));
    let many: Vec<Value> = (0..10).map(|i| frame(&format!("f{i}"), None)).collect();
    let after = state_of(Value::Array(many));
    let full = feedback(&before, &after, Some(&MCP_FEEDBACK_CAPS));
    let full_bytes = full.to_string().len();
    let tight = FeedbackCaps {
        max_total_bytes: full_bytes - 40,
        ..MCP_FEEDBACK_CAPS
    };
    let out = feedback(&before, &after, Some(&tight));
    let kept = out["unnamedNodes"].as_array().expect("list").len();
    assert!(kept < 10, "{out}");
    assert!(out.get("layoutHint").is_some(), "hint dropped first: {out}");
    assert_eq!(out["diagnosticsTruncated"], json!(true));
}
