//! Exports, for each case of a cases file, the HTML and React targets' output
//! and the layout engine's own bounds, so
//! `tools/check_export_layout.py` can compare them in a real browser. Ignored in normal runs: the tool sets
//! `OP_LAYOUT_CASES` (input JSON, `{"cases":[{"name","document"}]}`) and
//! `OP_LAYOUT_OUT_DIR` (output folder, receives `<name>.html`,
//! `<name>.jsx` and `<name>.layout.json`).

use std::collections::BTreeMap;

use op_codegen::{Codegen, Html, React};
use op_editor_core::EditorState;

use crate::*;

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
    let cases: serde_json::Value = serde_json::from_str(&text).expect("cases json");
    for case in cases["cases"].as_array().expect("cases array") {
        let name = case["name"].as_str().expect("case name");
        let document = jian_ops_schema::load_str(&case["document"].to_string())
            .expect("case document loads")
            .value;
        let out = std::path::Path::new(&out_dir);
        std::fs::write(out.join(format!("{name}.html")), Html.generate(&document))
            .expect("write html");
        std::fs::write(out.join(format!("{name}.jsx")), React.generate(&document))
            .expect("write jsx");

        let state = EditorState::from_document(document);
        let mut registry = ToolRegistry::default();
        registry.register(Box::new(snapshot_layout_snapshot(&state)));
        let arguments = BTreeMap::from([("maxDepth".to_string(), "64".to_string())]);
        let layout = match registry.dispatch(ToolCall {
            id: RequestId::Num(1),
            tool: "snapshot_layout".into(),
            arguments,
        }) {
            ToolResponse::Ok {
                json: Some(raw), ..
            } => raw,
            other => panic!("expected the layout json, got {other:?}"),
        };
        std::fs::write(out.join(format!("{name}.layout.json")), layout).expect("write layout");
    }
}
