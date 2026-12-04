//! Every MCP-facing `get_guidelines` schema lists the MCP topic set, and the
//! in-app copy never does.

use op_ai_skills::{guideline_topics, guideline_topics_for, PromptSurface};
use op_editor_core::EditorState;
use serde_json::Value;

use super::super::lean_profile::lean_tool_schemas;
use super::super::tool_profile::{schema_name, tool_search_schemas, McpAccessProfile, McpScopes};
use super::super::{tools_list_response, TOOL_SCHEMAS};

fn topic_enum(schema: &str) -> Vec<String> {
    let value: Value = serde_json::from_str(schema).expect("schema JSON");
    value["inputSchema"]["properties"]["topic"]["enum"]
        .as_array()
        .expect("topic enum")
        .iter()
        .map(|topic| topic.as_str().expect("topic string").to_string())
        .collect()
}

fn guidelines_entry<'a>(schemas: impl IntoIterator<Item = &'a str>) -> &'a str {
    schemas
        .into_iter()
        .find(|schema| schema_name(schema).as_deref() == Some("get_guidelines"))
        .expect("get_guidelines is listed")
}

#[test]
fn the_in_app_catalog_entry_keeps_the_in_app_topic_list() {
    let topics = topic_enum(guidelines_entry(TOOL_SCHEMAS.iter().copied()));
    assert_eq!(topics, guideline_topics_for(PromptSurface::InApp));
    assert!(topics.contains(&"craft".to_string()));
    assert!(!topics.contains(&"research".to_string()));
}

#[test]
fn the_full_tools_list_names_every_mcp_topic() {
    let response = tools_list_response(
        "1",
        &EditorState::new(),
        false,
        McpAccessProfile::UNRESTRICTED,
    );
    let value: Value = serde_json::from_str(&response).expect("tools/list JSON");
    let entry = value["result"]["tools"]
        .as_array()
        .expect("tools array")
        .iter()
        .find(|tool| tool["name"] == "get_guidelines")
        .expect("get_guidelines listed");
    let topics = topic_enum(&entry.to_string());
    assert_eq!(topics, guideline_topics());
    assert!(topics.contains(&"research".to_string()));
}

#[test]
fn the_lean_tools_list_names_every_mcp_topic() {
    let topics = topic_enum(guidelines_entry(
        lean_tool_schemas().iter().map(String::as_str),
    ));
    assert_eq!(topics, guideline_topics());
}

#[test]
fn tool_search_hands_out_the_mcp_topic_list() {
    for profile in [
        McpAccessProfile::UNRESTRICTED,
        McpAccessProfile::online(McpScopes::FULL),
    ] {
        let topics = topic_enum(guidelines_entry(
            tool_search_schemas(profile).iter().copied(),
        ));
        assert_eq!(topics, guideline_topics());
    }
}
