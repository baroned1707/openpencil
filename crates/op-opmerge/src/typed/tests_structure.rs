//! Id collisions and the reference rewrite, plus the aborts guarding it.

use serde_json::json;

use super::test_support::*;
use super::MergeAbort;

/// Both sides allocate `n5` (and `n6`) for different new nodes; MINE's nodes
/// are referenced by an instance, a sticky list and a child list.
fn colliding_documents() -> (
    jian_ops_schema::PenDocument,
    jian_ops_schema::PenDocument,
    jian_ops_schema::PenDocument,
) {
    let base = sample_base();
    let mine = edited(&base, |doc| {
        push_child(doc, "p1", text("n5", "mine's n5"));
        push_child(
            doc,
            "p1",
            json!({"type": "frame", "id": "n6", "name": "mine's n6",
                   "stickyChildren": ["n8"],
                   "children": [text("n8", "child of mine's n6")]}),
        );
        push_child(
            doc,
            "p1",
            json!({"type": "ref", "id": "r1", "ref": "n5",
                   "descendants": {"n5": {"content": "override"}}}),
        );
        push_child(
            doc,
            "p1",
            json!({"type": "frame", "id": "slotted", "slot": ["n5", "n8"]}),
        );
        doc["conversion"] = json!({"entries": [{
            "kind": "component", "key": "c", "nodeId": "n5",
            "nodeIds": {"src-a": "n5", "src-b": "n8"}
        }]});
    });
    let theirs = edited(&base, |doc| {
        push_child(doc, "p1", text("n5", "their n5"));
        push_child(doc, "p1", frame("n6", vec![]));
    });
    (base, mine, theirs)
}

#[test]
fn colliding_ids_remap_mine_and_every_reference_follows() {
    let (base, mine, theirs) = colliding_documents();
    let outcome = run_ok(&base, &mine, &theirs);
    let merged = &outcome.merged;

    let remaps: std::collections::HashMap<_, _> =
        outcome.report.remapped_ids.iter().cloned().collect();
    assert_eq!(remaps.len(), 2, "{remaps:?}");
    let (new5, new6) = (&remaps["n5"], &remaps["n6"]);

    // THEIRS keeps its ids and content.
    assert_eq!(node(merged, "n5").unwrap()["content"], "their n5");
    assert_eq!(
        node(merged, "n6").unwrap()["children"],
        json!([]).as_array().map(|_| json!([])).unwrap()
    );
    // MINE's nodes live on under fresh ids.
    assert_eq!(node(merged, new5).unwrap()["content"], "mine's n5");
    assert_eq!(node(merged, new6).unwrap()["name"], "mine's n6");
    assert_eq!(child_ids(merged, new6), vec!["n8"]);
    // Every reference MINE held follows the rename.
    let instance = node(merged, "r1").unwrap();
    assert_eq!(instance["ref"], json!(new5));
    assert!(instance["descendants"].get(new5.as_str()).is_some());
    assert!(instance["descendants"].get("n5").is_none());
    assert_eq!(node(merged, new6).unwrap()["stickyChildren"], json!(["n8"]));
    assert_eq!(
        node(merged, "slotted").unwrap()["slot"],
        json!([new5, "n8"])
    );
    let conversion = serde_json::to_value(&merged.conversion).unwrap();
    let entry = &conversion["entries"][0];
    assert_eq!(entry["nodeId"], json!(new5));
    assert_eq!(entry["nodeIds"], json!({"src-a": new5, "src-b": "n8"}));
    // No id appears twice.
    let mut ids = all_node_ids(merged);
    let total = ids.len();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), total);
    assert!(!new5.contains("__") && !new6.contains("__"));
}

#[test]
fn colliding_node_with_a_colliding_child_remaps_both() {
    let base = sample_base();
    let mine = edited(&base, |doc| {
        let mut mine_frame = frame("n5", vec![text("n6", "mine child")]);
        mine_frame["name"] = json!("mine frame");
        push_child(doc, "p1", mine_frame);
    });
    let theirs = edited(&base, |doc| {
        push_child(doc, "p1", frame("n5", vec![text("n6", "their child")]));
    });
    let outcome = run_ok(&base, &mine, &theirs);
    assert_eq!(outcome.report.remapped_ids.len(), 2);
    assert_eq!(
        node(&outcome.merged, "n6").unwrap()["content"],
        "their child"
    );
    let (_, new5) = &outcome.report.remapped_ids[0];
    let (_, new6) = &outcome.report.remapped_ids[1];
    assert_eq!(child_ids(&outcome.merged, new5), vec![new6.clone()]);
    assert_eq!(child_ids(&outcome.merged, "n5"), vec!["n6"]);
}

#[test]
fn equal_container_with_a_colliding_child_unifies_the_container() {
    // The container is the same new node on both sides; only the child differs.
    let base = sample_base();
    let mine = edited(&base, |doc| {
        push_child(doc, "p1", frame("n5", vec![text("n6", "mine child")]));
    });
    let theirs = edited(&base, |doc| {
        push_child(doc, "p1", frame("n5", vec![text("n6", "their child")]));
    });
    let outcome = run_ok(&base, &mine, &theirs);
    assert_eq!(outcome.report.remapped_ids.len(), 1);
    assert_eq!(child_ids(&outcome.merged, "n5").len(), 2);
    assert_eq!(
        node(&outcome.merged, "n6").unwrap()["content"],
        "their child"
    );
}

#[test]
fn same_new_node_on_both_sides_is_not_a_collision() {
    let base = sample_base();
    let added = edited(&base, |doc| push_child(doc, "p1", text("n5", "same")));
    let outcome = run_ok(&base, &added, &added);
    assert!(outcome.report.remapped_ids.is_empty());
    assert_eq!(outcome.merged, added);
}

#[test]
fn remapped_id_inside_untyped_json_aborts() {
    let base = sample_base();
    let mine = edited(&base, |doc| {
        push_child(
            doc,
            "p1",
            json!({"type": "frame", "id": "n5",
                   "events": {"onTap": [{"toggle": "n5"}]}}),
        );
    });
    let theirs = edited(&base, |doc| push_child(doc, "p1", text("n5", "theirs")));
    match run(&base, &mine, &theirs) {
        Err(MergeAbort::UntypedReference { id, holder }) => {
            assert_eq!(id, "n5");
            assert_eq!(holder, "n5");
        }
        other => panic!("expected UntypedReference, got {other:?}"),
    }
}

#[test]
fn tabs_children_edited_on_both_sides_abort() {
    let base = edited(&sample_base(), |doc| {
        push_child(
            doc,
            "p1",
            json!({"type": "tabs", "id": "tb",
                   "tabs": [{"value": "a", "label": "A"}],
                   "children": [frame("pa", vec![])]}),
        );
    });
    let mine = edited(&base, |doc| push_child(doc, "tb", frame("pb", vec![])));
    let theirs = edited(&base, |doc| push_child(doc, "tb", frame("pc", vec![])));
    assert_eq!(
        run(&base, &mine, &theirs).unwrap_err(),
        MergeAbort::TabsChangedOnBothSides("tb".to_owned())
    );
    // One-sided edits are fine.
    assert!(run(&base, &mine, &base).is_ok());
}

#[test]
fn parent_cycle_aborts() {
    // MINE moves f1 into f2; THEIRS moves f2 into f1.
    let base = sample_base();
    let mine = edited(&base, |doc| {
        let moved = find_mut(doc, "f1").unwrap().clone();
        remove_node(doc, "f1");
        push_child(doc, "f2", moved);
    });
    let theirs = edited(&base, |doc| {
        let moved = find_mut(doc, "f2").unwrap().clone();
        remove_node(doc, "f2");
        push_child(doc, "f1", moved);
    });
    let result = run(&base, &mine, &theirs);
    assert!(
        matches!(result, Err(MergeAbort::InvalidResult(_))),
        "{result:?}"
    );
}

#[test]
fn reference_already_dangling_in_every_input_is_tolerated() {
    let stale = edited(&sample_base(), |doc| {
        push_child(
            doc,
            "p2",
            json!({"type": "ref", "id": "stale", "ref": "gone"}),
        );
    });
    assert!(run(&stale, &stale, &stale).is_ok());
    // Both sides delete the master the stale-free instance used: no new dangle.
    let theirs = edited(&stale, |doc| remove_node(doc, "master"));
    let mine = edited(&stale, |doc| remove_node(doc, "master"));
    assert!(run(&stale, &mine, &theirs).is_ok());
}

#[test]
fn conversion_entry_pointing_at_a_node_theirs_deleted_aborts() {
    // Neither input dangles, but keeping MINE's entry while dropping the
    // untouched frame THEIRS deleted would.
    let base = sample_base();
    let mine = edited(&base, |doc| {
        doc["conversion"] = json!({"entries": [{"kind": "screen", "key": "k", "nodeId": "f2"}]});
    });
    let theirs = edited(&base, |doc| remove_node(doc, "f2"));
    let result = run(&base, &mine, &theirs);
    assert!(
        matches!(&result, Err(MergeAbort::InvalidResult(reason)) if reason.contains("conversion")),
        "{result:?}"
    );
}

#[test]
fn sticky_child_theirs_deleted_aborts() {
    let base = sample_base();
    let mine = edited(&base, |doc| {
        find_mut(doc, "f1").unwrap()["stickyChildren"] = json!(["t2"]);
    });
    let theirs = edited(&base, |doc| remove_node(doc, "t2"));
    let result = run(&base, &mine, &theirs);
    assert!(
        matches!(&result, Err(MergeAbort::InvalidResult(reason)) if reason.contains("sticky")),
        "{result:?}"
    );
}

#[test]
fn route_to_a_page_theirs_deleted_aborts() {
    let base = sample_base();
    let mine = edited(&base, |doc| {
        doc["routes"] = json!({"entry": "/", "routes": {"/": {"pageId": "p2"}}});
    });
    let theirs = edited(&base, |doc| remove_node(doc, "p2"));
    let result = run(&base, &mine, &theirs);
    assert!(
        matches!(&result, Err(MergeAbort::InvalidResult(reason)) if reason.contains("route")),
        "{result:?}"
    );
}
