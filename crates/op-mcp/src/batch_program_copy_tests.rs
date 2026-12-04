//! `C()` with `descendants` overrides, driven through the public
//! `BatchDesign` tool like the other `batch_program` suites.

use serde_json::Value;

use super::*;

const CARD: &str = r##"card=I("n10", {"type":"frame","name":"Card","width":200,"height":120,"children":[{"type":"text","id":"title","name":"Title","content":"Hi","width":100,"height":24}]})"##;

/// Serialized subtree of the node `binding` points at.
fn subtree(state: &EditorState, envelope: &Value, binding: &str) -> Value {
    let id = binding_id(envelope, binding);
    let node = op_editor_core::walkers::find_node(state.active_children(), &NodeId::new(&id))
        .expect("bound node");
    serde_json::to_value(node).expect("serializable node")
}

/// `content` of the first `text` child of a serialized node.
fn text_child_content(node: &Value) -> Value {
    node["children"]
        .as_array()
        .expect("children")
        .iter()
        .find(|child| child["type"] == "text")
        .expect("a text child")["content"]
        .clone()
}

#[test]
fn copy_applies_descendant_overrides_in_one_call() {
    let mut state = sample();
    let program = format!(
        "{CARD}\ncopy=C(card, null, {}) ",
        r##"{"name":"Card FR","descendants":{"title":{"content":"Bonjour"}}}"##
    );
    let (envelope, cmd) = call_operations(&state, &program);
    assert!(envelope.get("errors").is_none(), "{envelope}");
    assert!(state.apply(cmd.expect("command")));
    let copy = subtree(&state, &envelope, "copy");
    assert_eq!(copy["name"], "Card FR");
    assert_eq!(text_child_content(&copy), "Bonjour");
    let original = subtree(&state, &envelope, "card");
    assert_eq!(
        text_child_content(&original),
        "Hi",
        "the source stays untouched"
    );
}

#[test]
fn copy_with_an_unknown_descendant_key_applies_nothing() {
    let state = sample();
    let program = format!(
        "{CARD}\ncopy=C(card, null, {}) ",
        r##"{"descendants":{"missing":{"content":"x"}}}"##
    );
    let (envelope, cmd) = call_operations(&state, &program);
    assert!(
        cmd.is_none(),
        "a failing program is transactional: no command"
    );
    assert_eq!(envelope["applied"], Value::Bool(false), "{envelope}");
    let errors = envelope["errors"].as_array().expect("errors");
    assert_eq!(errors.len(), 1, "{envelope}");
    let message = errors[0]["error"].as_str().expect("error text");
    assert!(
        message.contains("missing") && message.contains("matches no node"),
        "{envelope}"
    );
}
