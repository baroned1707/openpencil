//! Exports, for each case of a cases file, the HTML and React targets' output
//! with node anchors and the layout engine's bounds of every anchored node, so
//! `tools/check_export_layout.py` can compare them in a real browser. Ignored
//! in normal runs: the tool sets `OP_LAYOUT_CASES` (input JSON,
//! `{"cases":[{"name","document"}]}`) and `OP_LAYOUT_OUT_DIR` (output folder,
//! receives `<name>.html`, `<name>.jsx` and `<name>.anchors.json`).
//!
//! The files come from the real `codegen_export` tool called with
//! `anchors: true`: the HTML has a `data-op` attribute on each element and
//! `<name>.anchors.json` is the `anchors` array of that result.

use std::collections::BTreeMap;

use op_editor_core::EditorState;
use serde_json::Value;

use crate::*;

fn export(state: &EditorState, framework: &str) -> Value {
    let arguments = BTreeMap::from([
        ("framework".to_string(), framework.to_string()),
        ("anchors".to_string(), "true".to_string()),
    ]);
    match codegen_export_snapshot(state).call(&arguments) {
        ToolOutcome::OkJson(text) => serde_json::from_str(&text).expect("export json"),
        other => panic!("expected the export json, got {other:?}"),
    }
}

#[test]
#[ignore = "driven by tools/check_export_layout.py"]
fn layout_html_parity_export() {
    let (Ok(cases_path), Ok(out_dir)) = (
        std::env::var("OP_LAYOUT_CASES"),
        std::env::var("OP_LAYOUT_OUT_DIR"),
    ) else {
        panic!("run this through tools/check_export_layout.py");
    };
    let text = std::fs::read_to_string(cases_path).expect("cases file");
    let cases: Value = serde_json::from_str(&text).expect("cases json");
    for case in cases["cases"].as_array().expect("cases array") {
        let name = case["name"].as_str().expect("case name");
        let document = jian_ops_schema::load_str(&case["document"].to_string())
            .expect("case document loads")
            .value;
        let state = EditorState::from_document(document);
        let out = std::path::Path::new(&out_dir);
        let html = export(&state, "html");
        std::fs::write(
            out.join(format!("{name}.html")),
            html["code"].as_str().expect("html code"),
        )
        .expect("write html");
        std::fs::write(
            out.join(format!("{name}.anchors.json")),
            html["anchors"].to_string(),
        )
        .expect("write anchors");
        let react = export(&state, "react");
        assert_eq!(
            react["anchors"], html["anchors"],
            "{name}: both targets anchor the same nodes"
        );
        std::fs::write(
            out.join(format!("{name}.jsx")),
            react["code"].as_str().expect("react code"),
        )
        .expect("write jsx");
    }
}
