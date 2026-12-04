//! Pins for the MCP-only `schema` guideline topic (the `node-schema` skill).
//!
//! The text is checked against `ops.schema.json`, the JSON schema that
//! `jian-ops-schema` tracks and drift-tests against its Rust types: the node
//! types, the fields named for each type and the enum values named for each
//! field must all exist there. Nothing here checks how well a model follows
//! the text. The "silently repaired" half of the page is checked against the
//! real normalizer in `op-mcp` (`schema_topic_repair_tests.rs`).

use std::collections::BTreeSet;

use serde_json::Value;

use crate::budget::estimate_tokens;
use crate::{
    all_guideline_topics, get_skill_by_name, guideline_for_surface, guideline_topics_for,
    resolve_skills, Phase, PromptSurface, ResolveOptions,
};

/// Hard cap for the text the MCP surface serves (skill plus the finalize line).
const SCHEMA_TOPIC_TOKEN_CAP: u32 = 1_800;

fn skill_text() -> String {
    get_skill_by_name("node-schema")
        .expect("node-schema is registered")
        .content
        .clone()
}

fn tracked_schema() -> Value {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../vendor/jian/crates/jian-ops-schema/bindings/ops.schema.json"
    );
    let raw = std::fs::read_to_string(path).expect("tracked ops.schema.json");
    serde_json::from_str(&raw).expect("ops.schema.json parses")
}

/// One `PenNode` variant as the JSON schema describes it: its `type` tag and
/// its property schemas.
struct Variant {
    tag: String,
    properties: serde_json::Map<String, Value>,
    required: Vec<String>,
}

fn variants(schema: &Value) -> Vec<Variant> {
    schema["definitions"]["PenNode"]["oneOf"]
        .as_array()
        .expect("PenNode oneOf")
        .iter()
        .map(|variant| {
            let properties = variant["properties"].as_object().expect("properties");
            Variant {
                tag: properties["type"]["enum"][0]
                    .as_str()
                    .expect("type tag")
                    .to_string(),
                properties: properties.clone(),
                required: variant["required"]
                    .as_array()
                    .expect("required")
                    .iter()
                    .map(|name| name.as_str().expect("required name").to_string())
                    .collect(),
            }
        })
        .collect()
}

/// Odd segments of a line split on backticks: every `code span`.
fn code_spans(text: &str) -> Vec<&str> {
    text.split('`').skip(1).step_by(2).collect()
}

/// The names part of a cell or line: the text before the first " - ", which
/// starts a free-text note.
fn names_part(text: &str) -> &str {
    text.split(" - ").next().unwrap_or(text)
}

fn table_rows<'a>(text: &'a str, header: &str) -> Vec<Vec<&'a str>> {
    let mut lines = text.lines().skip_while(|line| line.trim() != header);
    assert!(lines.next().is_some(), "table {header:?} is missing");
    lines
        .skip(1) // the |---|---| separator
        .take_while(|line| line.starts_with('|'))
        .map(|line| {
            line.trim()
                .trim_matches('|')
                .split('|')
                .map(str::trim)
                .collect()
        })
        .collect()
}

fn line_after<'a>(text: &'a str, prefix: &str) -> &'a str {
    text.lines()
        .find_map(|line| line.strip_prefix(prefix))
        .unwrap_or_else(|| panic!("line starting {prefix:?} is missing"))
}

fn assert_all_spans_are_properties(spans: &[&str], tags: &[&str], context: &str) {
    let schema = tracked_schema();
    let all = variants(&schema);
    let chosen: Vec<&Variant> = tags
        .iter()
        .map(|tag| {
            all.iter()
                .find(|variant| variant.tag == *tag)
                .unwrap_or_else(|| panic!("{context}: {tag:?} is not a PenNode type"))
        })
        .collect();
    assert!(!spans.is_empty(), "{context}: no field names listed");
    for field in spans {
        for variant in &chosen {
            assert!(
                variant.properties.contains_key(*field),
                "{context}: `{field}` is not a property of `{}`",
                variant.tag
            );
        }
    }
}

// --- surface and size -------------------------------------------------------

#[test]
fn node_schema_is_registered_but_never_auto_loaded() {
    assert!(skill_text().contains("batch_design"));
    for phase in [
        Phase::Planning,
        Phase::Generation,
        Phase::Validation,
        Phase::Maintenance,
    ] {
        for prompt in [
            "design a recipe app",
            "what is the node schema for a frame with fill and stroke",
            "silently repaired fields in batch_design",
            "write an .op node with textGrowth and iconFontName",
        ] {
            let context = resolve_skills(phase, prompt, &ResolveOptions::default());
            assert!(
                context
                    .skills
                    .iter()
                    .all(|skill| skill.meta.name != "node-schema"),
                "node-schema auto-loaded for {phase:?} / {prompt:?}"
            );
        }
    }
}

#[test]
fn schema_topic_is_served_on_the_mcp_surface_only() {
    assert!(all_guideline_topics().contains(&"schema"));
    assert!(guideline_topics_for(PromptSurface::Mcp).contains(&"schema"));
    assert!(!guideline_topics_for(PromptSurface::InApp).contains(&"schema"));
    assert!(guideline_for_surface("schema", PromptSurface::InApp).is_none());
    let mcp = guideline_for_surface("schema", PromptSurface::Mcp).expect("schema topic on MCP");
    assert!(mcp.contains("# The `.op` node schema"), "{mcp}");
}

#[test]
fn schema_topic_text_stays_under_the_hard_cap() {
    let served = guideline_for_surface("schema", PromptSurface::Mcp).expect("schema topic");
    let tokens = estimate_tokens(&served);
    assert!(
        tokens <= SCHEMA_TOPIC_TOKEN_CAP,
        "schema topic is {tokens} tokens, cap {SCHEMA_TOPIC_TOKEN_CAP}"
    );
    // A page this small that suddenly shrinks has lost its content.
    assert!(tokens >= 1_000, "schema topic shrank to {tokens} tokens");
    let frontmatter_budget = get_skill_by_name("node-schema").expect("skill").meta.budget;
    assert!(frontmatter_budget >= SCHEMA_TOPIC_TOKEN_CAP);
}

// --- drift against the real schema ------------------------------------------

#[test]
fn listed_node_types_are_exactly_the_pen_node_variants() {
    let schema = tracked_schema();
    let all = variants(&schema);
    let text = skill_text();
    let rows = table_rows(&text, "| type | fields |");
    let listed: Vec<&str> = rows.iter().flat_map(|row| code_spans(row[0])).collect();
    let listed_set: BTreeSet<&str> = listed.iter().copied().collect();
    let real: BTreeSet<&str> = all.iter().map(|variant| variant.tag.as_str()).collect();
    assert_eq!(
        listed_set, real,
        "the type table must list every PenNode variant and nothing else"
    );
}

#[test]
fn every_listed_node_type_deserializes_as_a_pen_node() {
    let schema = tracked_schema();
    for variant in variants(&schema) {
        let mut node = serde_json::json!({ "type": variant.tag, "id": "probe" });
        for required in &variant.required {
            if node.get(required).is_none() {
                node[required] = if required == "polygonCount" {
                    serde_json::json!(3)
                } else {
                    serde_json::json!("probe")
                };
            }
        }
        let parsed: Result<jian_ops_schema::node::PenNode, _> = serde_json::from_value(node);
        assert!(parsed.is_ok(), "{}: {:?}", variant.tag, parsed.err());
    }
}

#[test]
fn fields_named_for_a_type_are_properties_of_that_type() {
    let text = skill_text();
    let rows = table_rows(&text, "| type | fields |");
    assert!(rows.len() >= 10, "the type table lost rows");
    for row in rows {
        let tags = code_spans(row[0]);
        let cell = names_part(row[1]);
        assert!(
            cell.replace('`', "").split_whitespace().count() == code_spans(cell).len(),
            "field cell for {tags:?} must hold only `code` names before ' - ': {cell:?}"
        );
        assert_all_spans_are_properties(&code_spans(cell), &tags, &format!("{tags:?}"));
    }
}

#[test]
fn shared_and_container_field_lines_match_the_schema() {
    let text = skill_text();
    let all_tags: Vec<String> = variants(&tracked_schema())
        .into_iter()
        .map(|variant| variant.tag)
        .collect();
    let all_tags: Vec<&str> = all_tags.iter().map(String::as_str).collect();
    let shared = code_spans(names_part(line_after(&text, "Shared by every node: "))).to_vec();
    assert_all_spans_are_properties(&shared, &all_tags, "shared fields");
    let container = code_spans(names_part(line_after(
        &text,
        "Container fields (frame, group, rectangle): ",
    )))
    .to_vec();
    assert_all_spans_are_properties(&container, &["frame", "group", "rectangle"], "container");
}

// --- enum values -------------------------------------------------------------

/// Schema nodes `node` stands for: `$ref` followed, `anyOf`/`oneOf`/`allOf`
/// expanded and array `items` unwrapped.
fn expand<'a>(root: &'a Value, node: &'a Value, out: &mut Vec<&'a Value>, depth: usize) {
    if depth > 12 {
        return;
    }
    if let Some(reference) = node.get("$ref").and_then(Value::as_str) {
        let name = reference.rsplit('/').next().expect("ref name");
        expand(root, &root["definitions"][name], out, depth + 1);
        return;
    }
    for key in ["anyOf", "oneOf", "allOf"] {
        if let Some(items) = node.get(key).and_then(Value::as_array) {
            for item in items {
                expand(root, item, out, depth + 1);
            }
        }
    }
    if let Some(items) = node.get("items") {
        expand(root, items, out, depth + 1);
    }
    out.push(node);
}

/// Every string enum / const value reachable at `path` ("fill.type") on any
/// node type.
fn values_at(root: &Value, path: &str) -> BTreeSet<String> {
    let mut frontier: Vec<&Value> = Vec::new();
    for variant in root["definitions"]["PenNode"]["oneOf"]
        .as_array()
        .expect("variants")
    {
        frontier.push(variant);
    }
    for segment in path.split('.') {
        let mut next = Vec::new();
        for node in &frontier {
            let mut expanded = Vec::new();
            expand(root, node, &mut expanded, 0);
            for leaf in expanded {
                if let Some(property) = leaf.get("properties").and_then(|p| p.get(segment)) {
                    next.push(property);
                }
            }
        }
        frontier = next;
    }
    let mut values = BTreeSet::new();
    for node in frontier {
        let mut expanded = Vec::new();
        expand(root, node, &mut expanded, 0);
        for leaf in expanded {
            if let Some(options) = leaf.get("enum").and_then(Value::as_array) {
                values.extend(options.iter().filter_map(Value::as_str).map(String::from));
            }
            if let Some(constant) = leaf.get("const").and_then(Value::as_str) {
                values.insert(constant.to_string());
            }
        }
    }
    values
}

#[test]
fn enum_values_named_for_a_field_exist_in_the_schema() {
    let schema = tracked_schema();
    let text = skill_text();
    let rows = table_rows(&text, "| field | values |");
    assert!(rows.len() >= 12, "the values table lost rows");
    for row in rows {
        let path = *code_spans(row[0]).first().expect("field path");
        let known = values_at(&schema, path);
        assert!(
            !known.is_empty(),
            "`{path}` has no enum values in the schema"
        );
        let named = code_spans(names_part(row[1]));
        assert!(!named.is_empty(), "`{path}`: no values listed");
        for value in named {
            assert!(
                known.contains(value),
                "`{path}`: `{value}` is not in the schema ({known:?})"
            );
        }
    }
}

#[test]
fn the_page_keeps_its_load_bearing_sections() {
    let text = skill_text();
    for needle in [
        "Shared by every node: ",
        "Container fields (frame, group, rectangle): ",
        "| type | fields |",
        "| field | values |",
        "## Silently repaired",
        "| you write | stored as |",
        "document pixels",
        "first child paints on top",
    ] {
        assert!(text.contains(needle), "skill text lacks {needle:?}");
    }
}
