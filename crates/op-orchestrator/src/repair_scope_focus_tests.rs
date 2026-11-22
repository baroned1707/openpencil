//! The contract sweep lays out one root at a time (`layout_memo::with_root_focus`).
//! These tests hold it to the whole-page reference: the same repairs, the same
//! document.

use op_editor_core::EditorState;
use serde_json::{json, Value};

use crate::layout_memo::{with_layout_memo, LiveState};
use crate::loop_finalize::StateDocSink;
use crate::repair_scope::contract_sweep_with_focus;
use crate::repair_summary::RepairSummary;

/// `screens` mobile frames, each with muted text on a cream fill (a contrast
/// repair target), a fixed-width row whose columns overflow it, and a long
/// fixed-width headline.
pub(crate) fn screens_document(screens: usize) -> Value {
    let frames: Vec<Value> = (0..screens)
        .map(|index| {
            json!({
                "type": "frame", "id": format!("s{index}"), "name": format!("Screen {index}"),
                "x": (index % 4) as f64 * 450.0, "y": (index / 4) as f64 * 900.0,
                "width": 390, "height": 800, "layout": "vertical", "gap": 8, "padding": 16,
                "fill": [{"type": "solid", "color": "#F6F1E7"}],
                "children": [
                    {"type": "text", "id": format!("s{index}-muted"), "content": "Muted caption",
                     "fontSize": 14, "fontFamily": "Inter", "width": "fill_container",
                     "fill": [{"type": "solid", "color": "$--muted-foreground"}]},
                    {"type": "frame", "id": format!("s{index}-row"), "layout": "horizontal",
                     "width": "fill_container", "height": 40, "gap": 8,
                     "children": [
                        {"type": "frame", "id": format!("s{index}-a"), "width": 300, "height": 40},
                        {"type": "frame", "id": format!("s{index}-b"), "width": 300, "height": 40}]},
                    {"type": "text", "id": format!("s{index}-head"),
                     "content": "A very long headline that cannot fit on one line of this narrow screen",
                     "fontSize": 28, "fontFamily": "Inter", "width": 120, "textGrowth": "fixed-width",
                     "fill": [{"type": "solid", "color": "#1A1A1A"}]},
                ],
            })
        })
        .collect();
    json!({
        "version": "1.0.0",
        "themes": {"Mode": ["Light", "Dark"]},
        "variables": {"--muted-foreground": {"type": "color", "value": [
            {"value": "#64748B", "theme": {"Mode": "Light"}},
            {"value": "#94A3B8", "theme": {"Mode": "Dark"}}]}},
        "children": frames,
    })
}

pub(crate) fn state_of(document: &Value) -> EditorState {
    let loaded = jian_ops_schema::load_str(&document.to_string()).expect("document loads");
    EditorState::from_document(loaded.value)
}

/// Run the sweep over every root; the resulting document and what it applied.
fn swept(document: &Value, focus: bool) -> (Value, usize) {
    let mut state = state_of(document);
    let roots: Vec<String> = state
        .active_children()
        .iter()
        .map(|node| op_editor_core::PenNodeExt::id_str(node).to_string())
        .collect();
    let refs: Vec<&str> = roots.iter().map(String::as_str).collect();
    let before = state.document_revision();
    let live = LiveState::of(&state);
    let mut summary = RepairSummary::default();
    with_layout_memo(live, || {
        let mut sink = StateDocSink { state: &mut state };
        contract_sweep_with_focus(&mut sink, &refs, &mut summary, focus);
    });
    let changed = (state.document_revision() - before) as usize;
    (serde_json::to_value(&state.doc).expect("doc json"), changed)
}

/// Invariant: sweeping each root with a one-root layout makes the same
/// repairs as sweeping with the whole page laid out.
#[test]
fn focused_sweep_equals_the_whole_page_sweep() {
    let document = screens_document(24);
    let (reference, applied) = swept(&document, false);
    let (focused, focused_applied) = swept(&document, true);
    assert!(
        applied > 0,
        "the fixture must give the sweep something to repair"
    );
    assert_eq!(applied, focused_applied);
    assert_eq!(focused, reference);
}

/// The real document, when `OPENPENCIL_BENCH_DOC` names one: the same
/// comparison over its ~680 roots. Not run by default (the reference sweep
/// lays out the whole page for every pass).
#[test]
#[ignore = "needs OPENPENCIL_BENCH_DOC; slow"]
fn focused_sweep_equals_the_whole_page_sweep_on_the_real_document() {
    let path = std::env::var("OPENPENCIL_BENCH_DOC").expect("OPENPENCIL_BENCH_DOC");
    let text = std::fs::read_to_string(path).expect("read document");
    let document: Value = serde_json::from_str(&text).expect("document json");
    let (reference, applied) = swept(&document, false);
    let (focused, focused_applied) = swept(&document, true);
    println!("repairs applied: {applied}");
    assert_eq!(applied, focused_applied);
    assert!(focused == reference, "documents differ");
}
