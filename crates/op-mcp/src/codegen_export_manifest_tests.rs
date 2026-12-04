//! Section manifest and delta of `codegen_export` with `anchors: true`.

use std::collections::BTreeMap;

use op_editor_core::EditorState;
use serde_json::Value;

use super::codegen_export_manifest::content_hash;
use super::codegen_export_tool::codegen_export_snapshot;
use super::{McpTool, ToolOutcome};

/// Page text with `{HERO}`, `{ORDER}` and `{MOTION}` holes the tests fill.
fn page(hero_text: &str, roots: &[&str], duration_ms: u32) -> String {
    let all = |id: &str| match id {
        "hero" => format!(
            r##"{{"type":"frame","id":"hero","x":0,"y":0,"width":300,"height":100,"children":[
                 {{"type":"text","id":"title","content":"{hero_text}","x":4,"y":4}}]}}"##
        ),
        "card" => {
            r##"{"type":"rectangle","id":"card","x":0,"y":120,"width":80,"height":40}"##.into()
        }
        "foot" => format!(
            r##"{{"type":"rectangle","id":"foot","x":0,"y":200,"width":80,"height":10,
                "animations":[{{"trigger":"mount","keyframes":[
                  {{"offset":0,"values":{{"opacity":0}}}},{{"offset":1,"values":{{"opacity":1}}}}],
                  "durationMs":{duration_ms},"easing":"standard"}}]}}"##
        ),
        other => panic!("unknown root {other}"),
    };
    let children: Vec<String> = roots.iter().map(|id| all(id)).collect();
    format!(
        r##"{{"version":"1.0.0","pages":[{{"id":"p1","name":"Page","children":[{}]}}]}}"##,
        children.join(",")
    )
}

fn state_of(json: &str) -> EditorState {
    EditorState::from_document(jian_ops_schema::load_str(json).expect("fixture").value)
}

fn call(state: &EditorState, pairs: &[(&str, &str)]) -> ToolOutcome {
    let args: BTreeMap<String, String> = pairs
        .iter()
        .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
        .collect();
    codegen_export_snapshot(state).call(&args)
}

fn json_of(outcome: ToolOutcome) -> Value {
    match outcome {
        ToolOutcome::OkJson(text) => serde_json::from_str(&text).expect("json result"),
        other => panic!("expected OkJson, got {other:?}"),
    }
}

fn export(json: &str, framework: &str, extra: &[(&str, &str)]) -> Value {
    let mut pairs = vec![("framework", framework), ("anchors", "true")];
    pairs.extend_from_slice(extra);
    json_of(call(&state_of(json), &pairs))
}

/// `anchor -> contentHash` of the section entries of a result's manifest.
fn hashes(out: &Value) -> BTreeMap<String, String> {
    out["manifest"]
        .as_array()
        .expect("manifest")
        .iter()
        .filter(|entry| entry["anchor"] != "")
        .map(|entry| {
            (
                entry["anchor"].as_str().unwrap().to_string(),
                entry["contentHash"].as_str().unwrap().to_string(),
            )
        })
        .collect()
}

fn names(list: &Value) -> Vec<&str> {
    list.as_array()
        .expect("list")
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect()
}

const BOTH: [&str; 2] = ["html", "react"];
const ROOTS: [&str; 3] = ["hero", "card", "foot"];

#[test]
fn fnv1a64_matches_the_published_vectors() {
    assert_eq!(content_hash(""), "cbf29ce484222325");
    assert_eq!(content_hash("a"), "af63dc4c8601ec8c");
    assert_eq!(content_hash("foobar"), "85944171f73967e8");
}

#[test]
fn the_manifest_lists_each_section_then_the_shell_in_the_roadmap_shape() {
    for framework in BOTH {
        let out = export(&page("Hi", &ROOTS, 200), framework, &[]);
        let manifest = out["manifest"].as_array().expect("manifest");
        let anchors: Vec<&str> = manifest
            .iter()
            .map(|e| e["anchor"].as_str().unwrap())
            .collect();
        assert_eq!(anchors, ["hero", "card", "foot", ""], "{framework}");
        assert_eq!(manifest[0]["nodeId"], "hero");
        assert_eq!(manifest[0]["contentHash"].as_str().unwrap().len(), 16);
        // A full export is not a delta: no delta keys.
        for key in [
            "changed",
            "unchanged",
            "removed",
            "shellChanged",
            "sections",
        ] {
            assert!(out.get(key).is_none(), "{framework}: {key}");
        }
        assert!(out["code"].is_string() && out["files"].is_object());
    }
}

#[test]
fn the_hashes_are_the_same_for_two_exports_of_the_same_document() {
    for framework in BOTH {
        let json = page("Hi", &ROOTS, 200);
        assert_eq!(
            export(&json, framework, &[])["manifest"],
            export(&json, framework, &[])["manifest"],
            "{framework}"
        );
    }
}

#[test]
fn changing_one_sections_text_changes_only_that_hash() {
    for framework in BOTH {
        let before = hashes(&export(&page("Hi", &ROOTS, 200), framework, &[]));
        let after = hashes(&export(&page("Hello", &ROOTS, 200), framework, &[]));
        assert_ne!(before["hero"], after["hero"], "{framework}");
        assert_eq!(before["card"], after["card"], "{framework}");
        assert_eq!(before["foot"], after["foot"], "{framework}");
    }
}

#[test]
fn reordering_the_sections_changes_no_hash() {
    for framework in BOTH {
        let forward = export(&page("Hi", &ROOTS, 200), framework, &[]);
        let reversed = export(&page("Hi", &["foot", "card", "hero"], 200), framework, &[]);
        assert_eq!(hashes(&forward), hashes(&reversed), "{framework}");
    }
}

#[test]
fn without_anchors_the_result_is_unchanged_and_has_no_manifest_key() {
    let state = state_of(&page("Hi", &ROOTS, 200));
    for framework in BOTH {
        let plain = json_of(call(&state, &[("framework", framework)]));
        let off = json_of(call(
            &state,
            &[("framework", framework), ("anchors", "false")],
        ));
        assert_eq!(plain, off);
        let keys: Vec<&String> = plain.as_object().unwrap().keys().collect();
        assert_eq!(
            keys,
            ["framework", "nodeCount", "code", "files"],
            "{framework}"
        );
    }
}

#[test]
fn a_node_listed_twice_has_one_section_and_a_warning() {
    let state = state_of(&page("Hi", &ROOTS, 200));
    let out = json_of(call(
        &state,
        &[
            ("framework", "react"),
            ("anchors", "true"),
            ("nodeIds", "card,card"),
        ],
    ));
    assert_eq!(hashes(&out).len(), 1);
    let warnings = names(&out["warnings"]);
    assert!(warnings
        .iter()
        .any(|w| w.contains("card is exported more than once")));
}

#[test]
fn a_node_listed_with_its_ancestor_has_a_section_for_each() {
    let state = state_of(&page("Hi", &ROOTS, 200));
    let out = json_of(call(
        &state,
        &[
            ("framework", "react"),
            ("anchors", "true"),
            ("nodeIds", "hero,title"),
        ],
    ));
    let sections = hashes(&out);
    assert_eq!(sections.keys().collect::<Vec<_>>(), ["hero", "title"]);
}
