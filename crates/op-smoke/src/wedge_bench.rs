//! Timing harness for the operations an external agent runs through the live
//! MCP path against a very large document.
//!
//! Background: on the owner's machine the live MCP server stayed wedged for
//! tens of minutes behind ONE operation that ran on a connection thread
//! against a ~30k-node document. This harness times each candidate operation
//! on a clone of a loaded document so the slow one is named by a measurement,
//! and pins the cheap ones against a quadratic blow-up.
//!
//! - `OPENPENCIL_BENCH_DOC=<file.op>` + `--ignored --nocapture`: load that
//!   file through the app's own loader and print the timing table.
//! - No env var: the same table over a synthetic document of the same shape
//!   ([`super::wedge_bench_synth`]).
//! - [`no_operation_grows_quadratically`] (not ignored) runs a subset on a
//!   small synthetic document and on one twice its size.
//!
//! Every MCP call goes through `process_message_with_applier`, the function
//! both MCP transports share; its applier mirrors the live path (the host
//! applies the command to its own document, the connection thread re-applies
//! it to its snapshot), so apply cost is counted once here.

use std::time::{Duration, Instant};

use jian_ops_schema::node::PenNode;
use op_chat_agent::design_agent_tools::{
    post_write_diagnostics, with_font_catalog_file, PostWriteExtras, MCP_FEEDBACK_CAPS,
};
use op_editor_core::pen_node_ext::PenNodeExt;
use op_editor_core::EditorState;
use op_host_services::mcp_serve::process_message_with_applier;
use serde_json::{json, Value};

use super::wedge_bench_synth::{synthetic_document_source, SynthShape};

/// Node ids and names the operations aim at.
pub(crate) struct Targets {
    /// The top-level frame with the most descendants.
    pub biggest_frame: String,
    pub biggest_frame_name: String,
    /// Up to five text nodes inside it.
    pub text_ids: Vec<String>,
    pub total_nodes: usize,
}

fn count_nodes(node: &PenNode) -> usize {
    1 + node
        .children()
        .map_or(0, |kids| kids.iter().map(count_nodes).sum())
}

fn collect_texts(node: &PenNode, out: &mut Vec<String>) {
    if out.len() >= 5 {
        return;
    }
    if matches!(node, PenNode::Text(_)) {
        out.push(node.id_str().to_string());
    }
    for child in node.children().into_iter().flatten() {
        collect_texts(child, out);
    }
}

impl Targets {
    pub(crate) fn find(state: &EditorState) -> Targets {
        let roots = state.active_children();
        let biggest = roots
            .iter()
            .max_by_key(|root| count_nodes(root))
            .expect("the document has a frame");
        let mut text_ids = Vec::new();
        collect_texts(biggest, &mut text_ids);
        Targets {
            biggest_frame: biggest.id_str().to_string(),
            biggest_frame_name: biggest.base().name.clone().unwrap_or_default(),
            text_ids,
            total_nodes: roots.iter().map(count_nodes).sum(),
        }
    }
}

/// One MCP `tools/call` line.
fn line(tool: &str, arguments: Value) -> String {
    json!({
        "jsonrpc": "2.0", "id": 7, "method": "tools/call",
        "params": { "name": tool, "arguments": arguments },
    })
    .to_string()
}

/// Run one MCP call on `state`; returns its wall time and a short result note
/// (`ERR ...` when the call failed, so a wrong argument shows in the table).
pub(crate) fn mcp_call(
    state: &mut EditorState,
    tool: &str,
    arguments: Value,
) -> (Duration, String) {
    let request = line(tool, arguments);
    let started = Instant::now();
    let response =
        process_message_with_applier(state, &request, |_, state, cmd| state.apply(cmd.clone()));
    let elapsed = started.elapsed();
    let note = match response {
        // The budget stopping a call is the designed outcome, not a failed call.
        Ok(Some(text)) if text.contains("finalize_design stopped after") => {
            let stage = text
                .split("at stage ")
                .nth(1)
                .unwrap_or("")
                .split(';')
                .next();
            format!("budget stop at {}", stage.unwrap_or(""))
        }
        Ok(Some(text)) if text.contains("\"isError\":true") => {
            format!("ERR {}", text.chars().take(400).collect::<String>())
        }
        Ok(Some(text)) => format!("{} B", text.len()),
        Ok(None) => "no response".to_string(),
        Err(error) => format!("ERR {error}"),
    };
    (elapsed, note)
}

/// A new 40-node frame at the page root, as one `I(null, ...)` line.
fn insert_frame_operation() -> String {
    let mut children = Vec::new();
    for index in 0..38 {
        children.push(if index % 3 == 0 {
            json!({"type":"rectangle","name":"Bar","width":"fill_container","height":2,
                "fill":[{"type":"solid","color":"#E2E8F0"}]})
        } else {
            json!({"type":"text","content":format!("Row {index}"),"fontSize":14,
                "fontFamily":"Inter","width":"fill_container",
                "fill":[{"type":"solid","color":"#1A1A1A"}]})
        });
    }
    let frame = json!({
        "type":"frame","name":"Bench card","x":-3000,"y":-3000,"width":320,"height":900,
        "layout":"vertical","padding":16,"gap":8,
        "fill":[{"type":"solid","color":"#FFFFFF"}],
        "children": children,
    });
    format!("I(null, {frame})")
}

fn update_five_operations(targets: &Targets) -> String {
    targets
        .text_ids
        .iter()
        .take(5)
        .map(|id| format!("U(\"{id}\", {{\"content\":\"Edited\"}})"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Runs one operation on a fresh clone of the base document.
pub(crate) type RunOp = dyn Fn(&EditorState, &Targets) -> (Duration, String);

/// One measured operation.
pub(crate) struct Op {
    pub name: &'static str,
    /// Runs the operation on a fresh clone; returns its duration and a note.
    pub run: Box<RunOp>,
}

fn mcp_op(
    name: &'static str,
    arguments: impl Fn(&Targets) -> Value + 'static,
    tool: &'static str,
) -> Op {
    Op {
        name,
        run: Box::new(move |base, targets| {
            let mut state = base.clone();
            mcp_call(&mut state, tool, arguments(targets))
        }),
    }
}

/// Time a direct (non-MCP) closure over a clone.
fn direct_op(
    name: &'static str,
    work: impl Fn(&mut EditorState, &Targets) -> String + 'static,
) -> Op {
    Op {
        name,
        run: Box::new(move |base, targets| {
            let mut state = base.clone();
            let started = Instant::now();
            let note = work(&mut state, targets);
            (started.elapsed(), note)
        }),
    }
}

/// An MCP write followed by `undo` / `redo`; reports the undo time.
fn history_op(name: &'static str, redo: bool) -> Op {
    Op {
        name,
        run: Box::new(move |base, targets| {
            let mut state = base.clone();
            let operations = update_five_operations(targets);
            mcp_call(
                &mut state,
                "batch_design",
                json!({ "operations": operations }),
            );
            let (undo, note) = mcp_call(&mut state, "undo", json!({}));
            if !redo {
                return (undo, note);
            }
            mcp_call(&mut state, "redo", json!({}))
        }),
    }
}

/// Every operation, in report order.
pub(crate) fn all_ops() -> Vec<Op> {
    vec![
        direct_op("request_snapshot (narrowed clone)", |state, _| {
            let snapshot = op_editor_core::request_snapshot::narrowed_snapshot(state);
            format!("{} top-level", snapshot.active_children().len())
        }),
        direct_op("EditorState::clone (per-tool snapshot)", |state, _| {
            let copy = state.clone();
            format!("{} top-level", copy.active_children().len())
        }),
        direct_op("history snapshot capture (no anchor)", |state, _| {
            let snapshot = state.snapshot_for_history();
            format!("revision {}", snapshot.revision)
        }),
        // The steady state of every apply: one past entry exists, so unchanged
        // top-level nodes are compared and shared instead of cloned. The
        // untimed first commit is part of the setup, so this op reports the
        // second capture only.
        Op {
            name: "history snapshot capture (anchored)",
            run: Box::new(|base, _| {
                let mut state = base.clone();
                state.commit_history();
                let started = Instant::now();
                let snapshot = state.snapshot_for_history();
                (started.elapsed(), format!("revision {}", snapshot.revision))
            }),
        },
        direct_op("save serialise + hash (no disk)", |state, _| {
            let probe = op_host_services::doc_io::probe_save_bytes(state).expect("serialise");
            format!("{} B", probe.len)
        }),
        mcp_op("get_editor_state", |_| json!({}), "get_editor_state"),
        mcp_op("get_document_info", |_| json!({}), "get_document_info"),
        mcp_op("snapshot_layout (page)", |_| json!({}), "snapshot_layout"),
        mcp_op(
            "snapshot_layout depth=2",
            |_| json!({"depth": 2}),
            "snapshot_layout",
        ),
        mcp_op(
            "read_nodes biggest frame",
            |t| json!({"nodeIds": [t.biggest_frame], "depth": 12}),
            "read_nodes",
        ),
        mcp_op(
            "batch_get biggest frame",
            |t| json!({"nodeIds": [t.biggest_frame], "readDepth": 12}),
            "batch_get",
        ),
        mcp_op(
            "find_node_by_name",
            |t| json!({"name": t.biggest_frame_name}),
            "find_node_by_name",
        ),
        mcp_op(
            "batch_design insert 1 frame (40 nodes)",
            |_| json!({"operations": insert_frame_operation()}),
            "batch_design",
        ),
        mcp_op(
            "batch_design update 5 nodes",
            |t| json!({"operations": update_five_operations(t)}),
            "batch_design",
        ),
        mcp_op(
            "update_node (1 node)",
            |t| json!({"nodeId": t.text_ids[0], "data": {"name": "Renamed"}}),
            "update_node",
        ),
        mcp_op(
            "set_node_fill_hex",
            |t| json!({"node_id": t.text_ids[0], "hex": "#112233"}),
            "set_node_fill_hex",
        ),
        direct_op("post_write_diagnostics (active page)", |state, _| {
            let out =
                post_write_diagnostics(state, PostWriteExtras::default(), Some(&MCP_FEEDBACK_CAPS));
            format!("{} keys", out.len())
        }),
        mcp_op(
            "finalize_design (whole page)",
            |_| json!({}),
            "finalize_design",
        ),
        mcp_op(
            "finalize_design root_ids (scoped)",
            |t| json!({"root_ids": [t.biggest_frame]}),
            "finalize_design",
        ),
        mcp_op("get_design_quality", |_| json!({}), "get_design_quality"),
        mcp_op("lint_document", |_| json!({}), "lint_document"),
        mcp_op(
            "export_nodes one frame (png)",
            |t| json!({"nodeIds": [t.biggest_frame], "format": "png", "scale": 0.5}),
            "export_nodes",
        ),
        mcp_op(
            "get_screenshot one frame",
            |t| json!({"nodeIds": [t.biggest_frame]}),
            "get_screenshot",
        ),
        mcp_op(
            "get_screenshot whole page",
            |_| json!({"nodeId": "root"}),
            "get_screenshot",
        ),
        history_op("undo after a write", false),
        history_op("redo after undo", true),
    ]
}

/// Whether to print one line per operation start and end (a slow operation
/// would otherwise leave the report empty for minutes).
fn progress() -> bool {
    std::env::var_os("OPENPENCIL_BENCH_PROGRESS").is_some()
}

/// Median and max of `values` in milliseconds.
fn median_and_max(values: &[f64]) -> (f64, f64) {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    (sorted[sorted.len() / 2], sorted[sorted.len() - 1])
}

/// Run each op `runs` times and return `(name, median ms, max ms, note)`.
pub(crate) fn measure(
    base: &EditorState,
    ops: &[Op],
    runs: usize,
) -> Vec<(&'static str, f64, f64, String)> {
    let targets = Targets::find(base);
    // `OPENPENCIL_BENCH_ONLY` / `OPENPENCIL_BENCH_SKIP`: substring filters, so
    // one slow operation can be left out or run alone.
    let only = std::env::var("OPENPENCIL_BENCH_ONLY").ok();
    let skip = std::env::var("OPENPENCIL_BENCH_SKIP").ok();
    ops.iter()
        .filter(|op| {
            only.as_deref()
                .is_none_or(|needle| op.name.contains(needle))
        })
        .filter(|op| {
            skip.as_deref()
                .is_none_or(|needle| !op.name.contains(needle))
        })
        .map(|op| {
            let mut millis = Vec::new();
            let mut note = String::new();
            for _ in 0..runs {
                if progress() {
                    eprintln!("[bench] start {}", op.name);
                }
                let (elapsed, last) = (op.run)(base, &targets);
                millis.push(elapsed.as_secs_f64() * 1000.0);
                if progress() {
                    eprintln!(
                        "[bench] done  {}: {:.1} ms ({last})",
                        op.name,
                        millis[millis.len() - 1]
                    );
                }
                note = last;
            }
            let (median, max) = median_and_max(&millis);
            (op.name, median, max, note)
        })
        .collect()
}

/// The document to measure: the file named by `OPENPENCIL_BENCH_DOC`, else
/// the synthetic real-shaped one.
fn load_bench_document() -> (EditorState, String) {
    op_host_native::bundled_design_fonts::register();
    match std::env::var("OPENPENCIL_BENCH_DOC") {
        Ok(path) if !path.trim().is_empty() => {
            let state = op_host_services::doc_io::load_editor_state(
                std::path::Path::new(&path),
                op_editor_core::Locale::EnUs,
            )
            .expect("OPENPENCIL_BENCH_DOC loads");
            (state, path)
        }
        _ => (
            load_synthetic(SynthShape::REAL),
            "synthetic (real shape)".to_string(),
        ),
    }
}

pub(crate) fn load_synthetic(shape: SynthShape) -> EditorState {
    op_host_services::doc_io::load_editor_state_from_source(
        &synthetic_document_source(shape),
        op_editor_core::Locale::EnUs,
    )
    .expect("synthetic document loads")
}

/// Print the table; a row whose call failed makes the whole report invalid
/// (a failed call is fast and would read as a good number).
fn report(label: &str, base: &EditorState) {
    let targets = Targets::find(base);
    println!(
        "document: {label}: {} nodes, {} top-level, {} page(s), biggest frame {}",
        targets.total_nodes,
        base.active_children().len(),
        base.doc.pages.as_ref().map_or(1, Vec::len),
        targets.biggest_frame
    );
    // `OPENPENCIL_BENCH_RUNS` overrides the 3 runs (a minutes-long op).
    let runs = std::env::var("OPENPENCIL_BENCH_RUNS")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(3);
    let rows = measure(base, &all_ops(), runs);
    println!("| op | median ms | max ms | notes |\n|---|---|---|---|");
    for (name, median, max, note) in &rows {
        println!("| {name} | {median:.1} | {max:.1} | {note} |");
    }
    let failed: Vec<_> = rows
        .iter()
        .filter(|row| row.3.starts_with("ERR"))
        .map(|row| row.0)
        .collect();
    assert!(
        failed.is_empty(),
        "failed calls make the table invalid: {failed:?}"
    );
}

/// Time every operation on the benchmark document and print the table.
/// Run: `OPENPENCIL_BENCH_DOC=<file> cargo test -p op-smoke wedge_bench_timing_table -- --ignored --nocapture`
#[test]
#[ignore = "timing report; set OPENPENCIL_BENCH_DOC for the real document"]
fn wedge_bench_timing_table() {
    with_font_catalog_file(None, || {
        let (base, label) = load_bench_document();
        report(&label, &base);
    });
}

/// The brief's literal shape: 26 pages and about 450 top-level frames.
#[test]
#[ignore = "timing report on a 26-page synthetic document"]
fn wedge_bench_timing_table_26_pages() {
    with_font_catalog_file(None, || {
        let base = load_synthetic(SynthShape {
            frames: 450,
            pages: 26,
        });
        report("synthetic (26 pages, 450 frames)", &base);
    });
}

/// Operations pinned against a quadratic blow-up: the ones that scan or clone
/// the whole page.
fn scaling_ops() -> Vec<Op> {
    let wanted = [
        "request_snapshot (narrowed clone)",
        "history snapshot capture (anchored)",
        "save serialise + hash (no disk)",
        "get_editor_state",
        "snapshot_layout (page)",
        "batch_design insert 1 frame (40 nodes)",
        "batch_design update 5 nodes",
        "post_write_diagnostics (active page)",
        "finalize_design root_ids (scoped)",
        "get_design_quality",
    ];
    all_ops()
        .into_iter()
        .filter(|op| wanted.contains(&op.name))
        .collect()
}

/// Below this an operation is too quick to compare ratios.
const SCALING_FLOOR_MS: f64 = 40.0;

/// Best of two runs for every op: scheduler noise only ever adds time.
fn best_of_two(state: &EditorState, ops: &[Op]) -> Vec<(&'static str, f64, String)> {
    let first = measure(state, ops, 1);
    let second = measure(state, ops, 1);
    first
        .into_iter()
        .zip(second)
        .map(|(a, b)| (a.0, a.1.min(b.1), a.3))
        .collect()
}

/// Invariant: no pinned operation takes more than 3.5x as long on a document
/// twice as large (a linear one takes about 2x; a quadratic one 4x or more).
#[test]
fn no_operation_grows_quadratically() {
    with_font_catalog_file(None, || {
        op_host_native::bundled_design_fonts::register();
        // About 7.5k and 15k nodes: large enough to show growth, small enough
        // for a debug build.
        let small = load_synthetic(SynthShape::REAL.scaled_down(4));
        let large = load_synthetic(SynthShape::REAL.scaled_down(2));
        let ops = scaling_ops();
        let (small_rows, large_rows) = (best_of_two(&small, &ops), best_of_two(&large, &ops));
        let mut failures = Vec::new();
        for ((name, small_ms, note), (_, large_ms, _)) in small_rows.iter().zip(&large_rows) {
            println!("{name}: {small_ms:.1} ms -> {large_ms:.1} ms ({note})");
            assert!(!note.starts_with("ERR"), "{name} failed: {note}");
            if *large_ms > 3.5 * small_ms.max(SCALING_FLOOR_MS) {
                failures.push(format!("{name}: {small_ms:.1} ms -> {large_ms:.1} ms"));
            }
        }
        assert!(failures.is_empty(), "super-linear: {failures:#?}");
    });
}

/// Invariant: a write whose feedback budget is already spent still lands: the
/// document gains the new frame, and the result names the skipped scans.
#[test]
fn a_spent_feedback_budget_does_not_block_the_write() {
    use std::rc::Rc;
    with_font_catalog_file(None, || {
        let mut state = load_synthetic(SynthShape::REAL.scaled_down(40));
        let nodes_before = Targets::find(&state).total_nodes;
        let spent = Rc::new(op_orchestrator::work_budget::Budget::with_clock(
            Duration::from_secs(8),
            || Duration::from_secs(9),
        ));
        let request = line(
            "batch_design",
            json!({ "operations": insert_frame_operation() }),
        );
        let response = op_orchestrator::work_budget::with_budget(&spent, || {
            process_message_with_applier(&mut state, &request, |_, state, cmd| {
                state.apply(cmd.clone())
            })
        })
        .expect("dispatch")
        .expect("response");
        assert!(!response.contains("\"isError\":true"), "{response}");
        assert!(response.contains("diagnosticsSkipped"), "{response}");
        let nodes_after = Targets::find(&state).total_nodes;
        assert!(
            nodes_after > nodes_before + 30,
            "{nodes_before} -> {nodes_after}"
        );
    });
}
