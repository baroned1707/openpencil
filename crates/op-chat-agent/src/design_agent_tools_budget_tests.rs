//! The write-time scans under a request budget: a spent budget skips scans
//! and says so, a fast page returns the bytes it always did, and the scans
//! count each node about once. A child module of `design_agent_tools`.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use op_orchestrator::work_budget::{self, Budget};
use serde_json::{json, Value};

use super::*;

/// A page with one misspelled icon (an `iconIssues` line), `cards` cards of
/// three text nodes each, and an unresolved colour variable.
fn page(cards: usize) -> EditorState {
    let cards: Vec<Value> = (0..cards)
        .map(|index| {
            json!({"type": "frame", "id": format!("card{index}"), "layout": "vertical",
              "width": 300, "height": 120, "children": [
                {"type": "text", "id": format!("a{index}"), "content": "One", "fontSize": 14,
                 "fill": [{"type": "solid", "color": "#222222"}]},
                {"type": "text", "id": format!("b{index}"), "content": "Two", "fontSize": 14,
                 "fill": [{"type": "solid", "color": "#222222"}]},
                {"type": "text", "id": format!("c{index}"), "content": "Three", "fontSize": 14,
                 "fill": [{"type": "solid", "color": "$--missing"}]}]})
        })
        .collect();
    let mut children = vec![
        json!({"type": "icon_font", "id": "bad", "iconFontName": "no-such-glyph-xyz",
        "width": 20, "height": 20}),
    ];
    children.extend(cards);
    let document = json!({"version": "1.0.0", "children": [
        {"type": "frame", "id": "root", "layout": "vertical", "width": 390, "height": 4000,
         "fill": [{"type": "solid", "color": "#FFFFFF"}], "children": children}]});
    EditorState::from_document(
        jian_ops_schema::load_str(&document.to_string())
            .expect("page loads")
            .value,
    )
}

fn spent_budget() -> Rc<Budget> {
    Rc::new(Budget::with_clock(Duration::from_secs(8), || {
        Duration::from_secs(9)
    }))
}

fn with_fresh_state<R>(body: impl FnOnce(&EditorState) -> R) -> R {
    with_font_catalog_file(None, || body(&page(5)))
}

/// Invariant: a spent budget skips every scan, each named in
/// `diagnosticsSkipped` with the page size, and no scan result appears.
#[test]
fn a_spent_budget_names_every_skipped_scan() {
    with_fresh_state(|state| {
        let out = post_write_diagnostics_with_budget(
            state,
            PostWriteExtras::default(),
            Some(&MCP_FEEDBACK_CAPS),
            &spent_budget(),
        );
        let skipped: Vec<&str> = out["diagnosticsSkipped"]
            .as_array()
            .expect("diagnosticsSkipped")
            .iter()
            .map(|line| line.as_str().expect("line"))
            .collect();
        assert_eq!(skipped.len(), 7, "{skipped:?}");
        assert_eq!(
            skipped[0],
            "layout: page has 22 nodes, budget 8 s exceeded; run lint_document"
        );
        assert!(
            !out.contains_key("iconIssues"),
            "a skipped scan reports nothing"
        );
        assert!(!out.contains_key("variableIssues"));
    });
}

/// Invariant: a page scanned inside its budget returns exactly what an
/// effectively unlimited budget returns, and carries no skipped key.
#[test]
fn a_fast_page_is_byte_identical_and_has_no_skipped_key() {
    with_fresh_state(|state| {
        let default =
            post_write_diagnostics(state, PostWriteExtras::default(), Some(&MCP_FEEDBACK_CAPS));
        let unlimited = post_write_diagnostics_with_budget(
            state,
            PostWriteExtras::default(),
            Some(&MCP_FEEDBACK_CAPS),
            &Rc::new(Budget::new(Duration::from_secs(3600))),
        );
        assert!(!default.is_empty(), "the fixture has findings");
        assert!(default.contains_key("iconIssues") && default.contains_key("variableIssues"));
        assert!(!default.contains_key("diagnosticsSkipped"));
        assert_eq!(
            Value::Object(default).to_string(),
            Value::Object(unlimited).to_string()
        );
    });
}

/// Invariant: a budget that runs out in the middle of the scans keeps what the
/// earlier scans found and names the rest.
#[test]
fn a_budget_that_runs_out_midway_keeps_earlier_findings() {
    with_fresh_state(|state| {
        // Each clock read is one second later: 8 s lasts a few scan stages.
        let reads = Rc::new(Cell::new(0u64));
        let counter = Rc::clone(&reads);
        let budget = Rc::new(Budget::with_clock(Duration::from_secs(8), move || {
            counter.set(counter.get() + 1);
            Duration::from_secs(counter.get())
        }));
        let out = post_write_diagnostics_with_budget(
            state,
            PostWriteExtras::default(),
            Some(&MCP_FEEDBACK_CAPS),
            &budget,
        );
        let skipped = out["diagnosticsSkipped"].as_array().expect("skipped");
        assert!(!skipped.is_empty() && skipped.len() < 7, "{skipped:?}");
        assert!(budget.is_stopped());
    });
}

/// Invariant: the scans visit each node a bounded number of times. A scan run
/// twice (or a per-node rescan) doubles the count and breaks the bound.
#[test]
fn the_scans_count_each_node_about_three_times() {
    with_fresh_state(|state| {
        let budget = Rc::new(Budget::new(Duration::from_secs(3600)));
        post_write_diagnostics_with_budget(
            state,
            PostWriteExtras::default(),
            Some(&MCP_FEEDBACK_CAPS),
            &budget,
        );
        let nodes = 22; // root + icon + 5 cards of 4 nodes
        let seen = budget.nodes_seen();
        assert!(seen >= nodes, "ticks are being counted: {seen}");
        assert!(
            seen <= 3 * nodes + nodes / 2,
            "{seen} ticks for {nodes} nodes"
        );
    });
}

/// Invariant: an installed ambient budget governs a caller that does not pass
/// one (how a host or test bounds a whole request).
#[test]
fn the_ambient_budget_governs_the_default_entry_point() {
    with_fresh_state(|state| {
        let out = work_budget::with_budget(&spent_budget(), || {
            post_write_diagnostics(state, PostWriteExtras::default(), None)
        });
        assert!(out.contains_key("diagnosticsSkipped"));
    });
}
