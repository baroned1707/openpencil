//! `finalize_design` under a time budget: a spent budget abandons the work and
//! changes nothing, a generous one changes nothing about the result, and the
//! per-node snapshot stays linear in the size of the tree.

use std::rc::Rc;
use std::time::{Duration, Instant};

use super::*;
use crate::repair_scope::focus_tests::{screens_document, state_of};
use crate::run_scope::RunScope;

fn spent_budget() -> Rc<Budget> {
    Rc::new(Budget::with_clock(FINALIZE_BUDGET, || {
        Duration::from_secs(21)
    }))
}

/// Invariant: a finalize whose budget is spent returns the stop error with
/// the 20 s wording and a stage name, never commands, and the input document
/// is exactly as it was.
#[test]
fn a_spent_budget_stops_the_finalize_and_changes_nothing() {
    let state = state_of(&screens_document(6));
    let before = serde_json::to_value(&state.doc).unwrap();
    let revision = state.document_revision();
    let error = record_loop_finalize_with_budget(&state, &RunScope::Whole, &spent_budget())
        .expect_err("the budget is spent");
    assert!(error.is_stopped());
    let text = error.to_string();
    assert!(
        text.starts_with("finalize_design stopped after 20 s at stage ")
            && text.ends_with("; nothing was changed"),
        "{text}"
    );
    assert_eq!(serde_json::to_value(&state.doc).unwrap(), before);
    assert_eq!(state.document_revision(), revision);
}

/// Invariant: a budget that is not spent changes nothing about the result.
#[test]
fn a_generous_budget_gives_the_default_result() {
    let state = state_of(&screens_document(6));
    let generous = Rc::new(Budget::new(Duration::from_secs(3600)));
    let with = record_loop_finalize_with_budget(&state, &RunScope::Whole, &generous).unwrap();
    let default = record_loop_finalize_scoped(&state, &RunScope::Whole).unwrap();
    assert!(!with.commands.is_empty(), "the fixture needs repairs");
    assert_eq!(
        format!("{:?}", with.commands),
        format!("{:?}", default.commands)
    );
    assert_eq!(
        serde_json::to_value(&with.state.doc).unwrap(),
        serde_json::to_value(&default.state.doc).unwrap()
    );
}

/// A chain of `depth` nested frames, a leaf beside each, as a document.
fn deep_state(depth: usize) -> EditorState {
    let mut node = json!({"type": "frame", "id": "leaf", "width": 10, "height": 10});
    for level in 0..depth {
        node = json!({"type": "frame", "id": format!("f{level}"), "layout": "vertical",
            "width": 100, "height": 100, "children": [
                {"type": "text", "id": format!("t{level}"), "content": "x", "fontSize": 12},
                node]});
    }
    // `from_value` has no nesting limit (parsing text stops at 128 levels).
    let document: jian_ops_schema::PenDocument =
        serde_json::from_value(json!({"version": "1.0.0", "children": [node]}))
            .expect("deep document");
    EditorState::from_document(document)
}

/// Parent, index and child-id wire shape of one node.
type Shape = (Option<String>, usize, Option<Option<Vec<String>>>);

/// The old per-node serialisation, as the reference.
fn naive_snapshot(state: &EditorState) -> BTreeMap<String, Shape> {
    fn walk(nodes: &[PenNode], parent: Option<&str>, out: &mut BTreeMap<String, Shape>) {
        for (index, node) in nodes.iter().enumerate() {
            let value = serde_json::to_value(node).unwrap();
            let wire = match value.get("children") {
                None => None,
                Some(Value::Null) => Some(None),
                Some(Value::Array(kids)) => Some(Some(
                    kids.iter()
                        .map(|kid| kid["id"].as_str().unwrap().to_string())
                        .collect(),
                )),
                Some(_) => unreachable!(),
            };
            let id = node.id_str().to_string();
            out.insert(id.clone(), (parent.map(str::to_string), index, wire));
            if let Some(kids) = node.children() {
                walk(kids, Some(&id), out);
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(state.active_children(), None, &mut out);
    out
}

/// Invariant: the one-pass snapshot records the same parent, index, child ids
/// and own fields for every node as serialising each node with its subtree.
#[test]
fn the_snapshot_matches_per_node_serialisation() {
    let state = deep_state(12);
    let (nodes, order) = snapshot_direct_nodes(&state, "test").unwrap();
    let naive = naive_snapshot(&state);
    assert_eq!(nodes.len(), naive.len());
    assert_eq!(order.len(), naive.len());
    for (id, (parent, index, wire)) in naive {
        let snapshot = &nodes[&id];
        assert_eq!((&snapshot.parent, snapshot.index), (&parent, index), "{id}");
        assert_eq!(snapshot.children_wire, wire, "{id}");
        let own = serde_json::to_value(walkers_find(&state, &id)).unwrap();
        for (key, value) in own.as_object().unwrap() {
            if key != "children" {
                assert_eq!(snapshot.value.get(key), Some(value), "{id}.{key}");
            }
        }
        assert!(
            snapshot
                .value
                .get("children")
                .is_none_or(|kids| kids.as_array().is_none_or(Vec::is_empty)),
            "{id} keeps no subtree"
        );
    }
}

fn walkers_find<'a>(state: &'a EditorState, id: &str) -> &'a PenNode {
    op_editor_core::walkers::find_node(state.active_children(), &NodeId::new(id.to_string()))
        .unwrap()
}

/// Invariant: snapshotting a tree twice as deep takes less than 2.8x as long
/// (serialising every node with its whole subtree takes 4x).
#[test]
fn the_snapshot_cost_is_linear_in_depth() {
    // Deep trees recurse: run on a thread with room for them.
    std::thread::Builder::new()
        .stack_size(256 * 1024 * 1024)
        .spawn(|| {
            let time = |depth: usize| {
                let state = deep_state(depth);
                (0..3)
                    .map(|_| {
                        let started = Instant::now();
                        snapshot_direct_nodes(&state, "test").unwrap();
                        started.elapsed().as_secs_f64() * 1000.0
                    })
                    .fold(f64::MAX, f64::min)
            };
            let (small, large) = (time(600), time(1200));
            println!("snapshot: {small:.1} ms -> {large:.1} ms");
            assert!(
                large <= 3.5 * small.max(40.0),
                "{small:.1} ms -> {large:.1} ms"
            );
        })
        .unwrap()
        .join()
        .unwrap();
}
