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

fn call_of(tool: &str) -> op_mcp::ToolCall {
    op_mcp::parse_tool_call(
        &json!({
            "jsonrpc": "2.0", "id": 9, "method": "tools/call",
            "params": { "name": tool, "arguments": {} },
        })
        .to_string(),
    )
    .expect("call")
}

/// A page with more nodes than the small-writer limit.
fn large_page() -> EditorState {
    let mut state = EditorState::new();
    let rows = super::SMALL_WRITER_NODE_LIMIT + 5;
    write(
        &mut state,
        &format!(
            "const root=I(\"document\",{{type:\"frame\",name:\"Big\",width:400,height:400}});\nfor (let i=0;i<{rows};i++) I(root,{{type:\"rectangle\",name:\"r\"+i,width:4,height:4}});"
        ),
    );
    state
}

/// Invariant: the name snapshot (O(nodes)) is taken only when the write's
/// diagnostics will run. `update_node` on a large page skips them, so it must
/// not pay for the snapshot either; whole-tree writers and small pages do.
#[test]
fn the_name_snapshot_is_not_taken_when_diagnostics_are_skipped() {
    let large = large_page();
    let small = EditorState::new();
    let taken = std::cell::Cell::new(0);
    let capture = |state: &EditorState, page: usize| {
        taken.set(taken.get() + 1);
        super::NodeNameSnapshot::capture(state, page)
    };

    let skipped =
        super::names_before_write_for_tests(Some(&call_of("update_node")), &large, &capture);
    assert!(skipped.is_none());
    assert_eq!(taken.get(), 0, "snapshot taken for a skipped write");

    let not_a_feedback_call = super::names_before_write_for_tests(None, &small, &capture);
    assert!(not_a_feedback_call.is_none());
    assert_eq!(taken.get(), 0);

    assert!(
        super::names_before_write_for_tests(Some(&call_of("update_node")), &small, &capture)
            .is_some()
    );
    assert!(
        super::names_before_write_for_tests(Some(&call_of("batch_design")), &large, &capture)
            .is_some()
    );
    assert_eq!(taken.get(), 2);
}
