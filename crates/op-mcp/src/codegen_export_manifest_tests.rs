//! Section manifest and delta of `codegen_export` with `anchors: true`.

use std::collections::BTreeMap;

use op_editor_core::EditorState;
use serde_json::{json, Value};

use super::codegen_export_manifest::{content_hash, parse_previous};
use super::codegen_export_tool::codegen_export_snapshot;
use super::{McpTool, ToolErrorCode, ToolOutcome};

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
        // The shell is the same too, so the delta of a pure reorder is empty.
        let delta = export(
            &page("Hi", &["foot", "card", "hero"], 200),
            framework,
            &[("previousManifest", &forward["manifest"].to_string())],
        );
        assert!(names(&delta["changed"]).is_empty(), "{framework}");
        assert_eq!(delta["shellChanged"], false);
    }
}

#[test]
fn a_delta_returns_only_the_changed_sections() {
    for framework in BOTH {
        let first = export(&page("Hi", &ROOTS, 200), framework, &[]);
        let delta = export(
            &page("Hello", &ROOTS, 200),
            framework,
            &[("previousManifest", &first["manifest"].to_string())],
        );
        assert_eq!(names(&delta["changed"]), ["hero"], "{framework}");
        assert_eq!(names(&delta["unchanged"]), ["card", "foot"]);
        assert!(names(&delta["removed"]).is_empty());
        assert_eq!(delta["shellChanged"], false);
        let sections = delta["sections"].as_array().unwrap();
        assert_eq!(sections.len(), 1);
        assert_eq!(sections[0]["anchor"], "hero");
        assert!(sections[0]["code"].as_str().unwrap().contains("Hello"));
        // Nothing but the changed sections: no whole-file code.
        assert!(delta.get("code").is_none() && delta.get("files").is_none());
        // The new manifest is there to pass to the next run.
        assert_eq!(hashes(&delta).len(), 3);
    }
}

#[test]
fn an_added_section_is_changed_and_a_removed_one_is_removed() {
    for framework in BOTH {
        let first = export(&page("Hi", &["hero", "card"], 200), framework, &[]);
        let delta = export(
            &page("Hi", &["hero", "foot"], 200),
            framework,
            &[("previousManifest", &first["manifest"].to_string())],
        );
        assert_eq!(names(&delta["changed"]), ["foot"], "{framework}");
        assert_eq!(names(&delta["unchanged"]), ["hero"]);
        assert_eq!(names(&delta["removed"]), ["card"]);
        assert_eq!(delta["sections"][0]["anchor"], "foot");
    }
}

#[test]
fn a_motion_only_change_moves_the_section_that_owns_the_animated_node() {
    // The exported motion declares its duration inline on the animated element
    // (`animation: name 900ms ...`), so only that element's section changes;
    // the head's keyframes carry no duration and the shell stays put.
    let first = export(&page("Hi", &ROOTS, 200), "html", &[]);
    let delta = export(
        &page("Hi", &ROOTS, 900),
        "html",
        &[("previousManifest", &first["manifest"].to_string())],
    );
    assert_eq!(names(&delta["changed"]), ["foot"]);
    assert_eq!(delta["shellChanged"], false);
    assert!(delta["sections"][0]["code"]
        .as_str()
        .unwrap()
        .contains("900ms"));
}

#[test]
fn a_manifest_without_a_shell_entry_counts_the_shell_as_changed() {
    let first = export(&page("Hi", &ROOTS, 200), "react", &[]);
    let mut entries = first["manifest"].as_array().unwrap().clone();
    entries.retain(|entry| entry["anchor"] != "");
    let delta = export(
        &page("Hi", &ROOTS, 200),
        "react",
        &[("previousManifest", &json!(entries).to_string())],
    );
    assert_eq!(delta["shellChanged"], true);
    assert!(names(&delta["changed"]).is_empty());
}

#[test]
fn the_whole_earlier_result_is_accepted_as_the_previous_manifest() {
    let first = export(&page("Hi", &ROOTS, 200), "react", &[]);
    let delta = export(
        &page("Hi", &ROOTS, 200),
        "react",
        &[("previousManifest", &first.to_string())],
    );
    assert_eq!(names(&delta["unchanged"]), ROOTS);
}

#[test]
fn an_empty_previous_manifest_makes_every_section_new() {
    let delta = export(
        &page("Hi", &ROOTS, 200),
        "react",
        &[("previousManifest", "[]")],
    );
    assert_eq!(names(&delta["changed"]), ROOTS);
    assert_eq!(delta["sections"].as_array().unwrap().len(), 3);
}

#[test]
fn a_malformed_previous_manifest_is_an_invalid_argument() {
    let state = state_of(&page("Hi", &ROOTS, 200));
    let bad = [
        ("not json", "must be a JSON array"),
        ("{\"x\":1}", "must be a JSON array"),
        ("42", "must be a JSON array"),
        ("[1]", "entry 0 needs string fields"),
        (r#"[{"anchor":"a"}]"#, "entry 0 needs string fields"),
        (
            r#"[{"anchor":"a","contentHash":3}]"#,
            "entry 0 needs string fields",
        ),
        (
            r#"[{"anchor":"a","contentHash":"1"},{"anchor":"a","contentHash":"2"}]"#,
            "more than once",
        ),
        (
            r#"[{"anchor":"","contentHash":"1"},{"anchor":"","contentHash":"2"}]"#,
            "more than once",
        ),
    ];
    for (raw, expected) in bad {
        match call(
            &state,
            &[
                ("framework", "html"),
                ("anchors", "true"),
                ("previousManifest", raw),
            ],
        ) {
            ToolOutcome::Err(ToolErrorCode::InvalidArgument, message) => {
                assert!(message.contains(expected), "{raw}: {message}")
            }
            other => panic!("{raw}: expected InvalidArgument, got {other:?}"),
        }
    }
}

#[test]
fn a_previous_manifest_over_the_size_cap_is_refused() {
    let entry = r#"{"anchor":"a","contentHash":"1"}"#;
    let many = format!("[{}]", vec![entry; 10_001].join(","));
    assert!(parse_previous(&many).is_err_and(|e| e.contains("entries")));
    let huge = format!("[\"{}\"]", "x".repeat(1 << 20));
    assert!(parse_previous(&huge).is_err_and(|e| e.contains("bytes")));
}

#[test]
fn a_previous_manifest_without_anchors_is_an_invalid_argument() {
    let state = state_of(&page("Hi", &ROOTS, 200));
    for flags in [&[][..], &[("anchors", "false")][..]] {
        let mut pairs = vec![("framework", "html"), ("previousManifest", "[]")];
        pairs.extend_from_slice(flags);
        match call(&state, &pairs) {
            ToolOutcome::Err(ToolErrorCode::InvalidArgument, message) => {
                assert!(message.contains("needs anchors"), "{message}")
            }
            other => panic!("expected InvalidArgument, got {other:?}"),
        }
    }
}

/// The exact `code` of the three-root page without `anchors`: no `data-op`
/// attribute and no section markers. Written out by hand, not generated
/// (motion in the compiled-keyframes form, with the timing inline).
const PLAIN_HTML: &str = concat!(
    "<!-- Generated by OpenPencil — codegen::Html -->\n",
    "<!DOCTYPE html>\n",
    "<html><head><meta charset=\"utf-8\"><style>\n",
    "@keyframes op-foot-0 {\n  0% {\n    opacity: 0;\n    animation-timing-function: cubic-bezier(0.2,0,0,1);\n  }\n  100% {\n    opacity: 1;\n  }\n}\n",
    "@media (prefers-reduced-motion: reduce) {\n  [data-op-motion-node=\"foot\"] {\n",
    "    animation-duration: 0s !important;\n    animation-delay: 0s !important;\n",
    "    animation-iteration-count: 1 !important;\n    transition: none !important;\n  }\n}\n",
    "</style>\n</head>\n<body>\n",
    "  <div style=\"position:absolute;left:0px;top:0px;width:300px;height:100px\">\n",
    "    <span style=\"position:absolute;left:4px;top:4px;width:0px;height:0px\">Hi</span>\n",
    "  </div>\n",
    "  <div style=\"position:absolute;left:0px;top:120px;width:80px;height:40px\"></div>\n",
    "  <div data-op-motion-node=\"foot\" style=\"position:absolute;left:0px;top:200px;width:80px;height:10px;animation:op-foot-0 200ms linear 0ms 1 both\"></div>\n",
    "</body></html>\n",
);

const PLAIN_REACT: &str = concat!(
    "// Generated by OpenPencil — codegen::React\n",
    "import React from 'react';\n\n",
    "export default function Page() {\n  return (\n    <>\n",
    "      <div style={{position: 'absolute', left: 0, top: 0, width: 300, height: 100}}>\n",
    "        <span style={{position: 'absolute', left: 4, top: 4, width: 0, height: 0}}>Hi</span>\n",
    "      </div>\n",
    "      <div style={{position: 'absolute', left: 0, top: 120, width: 80, height: 40}} />\n",
    "      <div style={{position: 'absolute', left: 0, top: 200, width: 80, height: 10}} />\n",
    "    </>\n  );\n}\n",
);

#[test]
fn without_anchors_the_result_is_unchanged_and_has_no_manifest_key() {
    let state = state_of(&page("Hi", &ROOTS, 200));
    for (framework, file, expected) in [
        ("html", "component.html", PLAIN_HTML),
        ("react", "component.tsx", PLAIN_REACT),
    ] {
        let plain = json_of(call(&state, &[("framework", framework)]));
        let off = json_of(call(
            &state,
            &[("framework", framework), ("anchors", "false")],
        ));
        assert_eq!(plain, off);
        // The literal output of the generator before anchors existed.
        assert_eq!(plain["code"], expected, "{framework}");
        assert_eq!(plain["files"][file], expected, "{framework}");
        assert_eq!(plain["nodeCount"], 3, "{framework}");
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
