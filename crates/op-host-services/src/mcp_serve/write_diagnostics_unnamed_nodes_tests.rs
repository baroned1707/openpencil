//! `unnamedNodes` through the real MCP write path: a `batch_design` that
//! inserts a frame without a `name` reports it, named nodes do not, and an
//! unnamed node from an earlier write is not reported again.

use op_editor_core::EditorState;
use serde_json::{json, Value};

use super::super::tool_profile::McpAccessProfile;
use super::super::{process_message_with_applier_profiled, tool_text};

fn write(state: &mut EditorState, script: &str) -> Value {
    let line = json!({
        "jsonrpc": "2.0", "id": 5, "method": "tools/call",
        "params": { "name": "batch_design", "arguments": { "script": script } },
    })
    .to_string();
    let response = process_message_with_applier_profiled(
        state,
        &line,
        McpAccessProfile::UNRESTRICTED,
        |_, state, cmd| state.apply(cmd.clone()),
    )
    .expect("dispatch")
    .expect("response");
    serde_json::from_str(&tool_text(&response)).expect("result json")
}

#[test]
fn an_unnamed_frame_is_reported_with_its_hint_and_a_named_one_is_not() {
    let result = write(
        &mut EditorState::new(),
        r##"I(null, {"type":"frame","id":"bare","width":200,"height":100,"layout":"none"});
I(null, {"type":"frame","id":"hero","name":"Hero","width":200,"height":100,"layout":"none"});"##,
    );
    assert_eq!(
        result["unnamedNodes"],
        // The write path assigns its own ids: `bare` becomes n1.
        json!(["node n1 (frame) has no name"]),
        "{result}"
    );
    assert!(result["layoutHint"]
        .as_str()
        .expect("hint")
        .contains("unnamedNodes: name these nodes so the layer tree reads"));
}

#[test]
fn a_fully_named_write_has_no_unnamed_nodes_key() {
    let result = write(
        &mut EditorState::new(),
        r##"I(null, {"type":"frame","id":"hero","name":"Hero","width":200,"height":100,"layout":"none",
  "children":[{"type":"text","id":"label","content":"Hello"}]});"##,
    );
    assert!(result.get("unnamedNodes").is_none(), "{result}");
}

#[test]
fn an_unnamed_node_from_an_earlier_write_is_not_reported_again() {
    let mut state = EditorState::new();
    let first = write(
        &mut state,
        r##"I(null, {"type":"frame","id":"bare","width":200,"height":100,"layout":"none"});"##,
    );
    assert!(first.get("unnamedNodes").is_some(), "{first}");
    let second = write(
        &mut state,
        r##"I(null, {"type":"frame","id":"hero","name":"Hero","x":300,"width":200,"height":100,"layout":"none"});"##,
    );
    assert!(second.get("unnamedNodes").is_none(), "{second}");
}
