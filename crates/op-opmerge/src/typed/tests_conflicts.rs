//! Same-property conflicts, delete-versus-modify and child reorder.

use serde_json::json;

use super::test_support::*;

#[test]
fn same_property_conflict_keeps_mine_and_counts_it() {
    let base = sample_base();
    let mine = edited(&base, |doc| {
        let t1 = find_mut(doc, "t1").unwrap();
        t1["content"] = json!("mine");
        t1["x"] = json!(10.0);
    });
    let theirs = edited(&base, |doc| {
        let t1 = find_mut(doc, "t1").unwrap();
        t1["content"] = json!("theirs");
        t1["y"] = json!(20.0);
    });
    let outcome = run_ok(&base, &mine, &theirs);
    let merged = node(&outcome.merged, "t1").unwrap();
    assert_eq!(merged["content"], "mine", "conflicting property: MINE");
    assert_eq!(merged["x"], 10.0, "MINE-only property kept");
    assert_eq!(merged["y"], 20.0, "THEIRS-only property taken");
    assert_eq!(outcome.report.kept_mine_on_conflict, 1);
    assert_eq!(outcome.report.updated_from_theirs, 1);
}

#[test]
fn both_move_a_node_differently_mine_wins() {
    let base = sample_base();
    let moved = |target: &'static str| {
        edited(&base, move |doc| {
            let taken = node_clone(doc, "t1");
            remove_node(doc, "t1");
            push_child(doc, target, taken);
        })
    };
    let outcome = run_ok(&base, &moved("f2"), &moved("p2"));
    assert_eq!(child_ids(&outcome.merged, "f2"), vec!["t3", "t1"]);
    assert!(!child_ids(&outcome.merged, "p2").contains(&"t1".to_owned()));
    assert_eq!(outcome.report.kept_mine_on_conflict, 1);
}

#[test]
fn one_sided_move_is_taken() {
    let base = sample_base();
    let theirs = edited(&base, |doc| {
        let taken = node_clone(doc, "t1");
        remove_node(doc, "t1");
        push_child(doc, "f2", taken);
    });
    let mine = edited(&base, |doc| {
        find_mut(doc, "t1").unwrap()["x"] = json!(5.0);
    });
    let outcome = run_ok(&base, &mine, &theirs);
    assert_eq!(child_ids(&outcome.merged, "f2"), vec!["t3", "t1"]);
    assert_eq!(node(&outcome.merged, "t1").unwrap()["x"], 5.0);
}

fn node_clone(doc: &mut serde_json::Value, id: &str) -> serde_json::Value {
    find_mut(doc, id).unwrap().clone()
}

#[test]
fn deleted_by_theirs_but_modified_by_mine_is_kept() {
    let base = sample_base();
    let mine = edited(&base, |doc| {
        find_mut(doc, "t3").unwrap()["content"] = json!("mine edit");
    });
    let theirs = edited(&base, |doc| remove_node(doc, "f2"));
    let outcome = run_ok(&base, &mine, &theirs);
    assert_eq!(node(&outcome.merged, "t3").unwrap()["content"], "mine edit");
    assert!(node(&outcome.merged, "f2").is_some(), "ancestor chain kept");
    // The edited text and the frame kept to hold it.
    assert_eq!(outcome.report.deleted_vs_modified_kept, 2);
}

#[test]
fn deleted_by_mine_but_modified_by_theirs_is_kept() {
    let base = sample_base();
    let mine = edited(&base, |doc| remove_node(doc, "f1"));
    let theirs = edited(&base, |doc| {
        find_mut(doc, "t2").unwrap()["content"] = json!("theirs edit");
    });
    let outcome = run_ok(&base, &mine, &theirs);
    assert_eq!(child_ids(&outcome.merged, "f1"), vec!["t2"]);
    assert_eq!(
        node(&outcome.merged, "t2").unwrap()["content"],
        "theirs edit"
    );
    assert_eq!(outcome.report.deleted_vs_modified_kept, 2);
}

#[test]
fn deleted_by_both_or_untouched_stays_deleted() {
    let base = sample_base();
    let mine = edited(&base, |doc| remove_node(doc, "t1"));
    let theirs = edited(&base, |doc| {
        remove_node(doc, "t1");
        remove_node(doc, "t3");
    });
    let outcome = run_ok(&base, &mine, &theirs);
    assert!(node(&outcome.merged, "t1").is_none());
    assert!(node(&outcome.merged, "t3").is_none());
    assert_eq!(outcome.report.deleted_from_theirs, 1);
    assert_eq!(outcome.report.deleted_vs_modified_kept, 0);
}

#[test]
fn deleted_master_survives_while_a_kept_instance_needs_it() {
    let base = sample_base();
    let mine = edited(&base, |doc| remove_node(doc, "master"));
    let theirs = edited(&base, |doc| {
        push_child(
            doc,
            "p2",
            json!({"type": "ref", "id": "inst2", "ref": "master"}),
        );
    });
    let outcome = run_ok(&base, &mine, &theirs);
    assert!(node(&outcome.merged, "master").is_some());
    assert!(node(&outcome.merged, "inst2").is_some());
    assert!(outcome.report.deleted_vs_modified_kept >= 1);
}

#[test]
fn one_sided_reorder_is_taken_with_edits_on_the_other_side() {
    let base = edited(&sample_base(), |doc| {
        push_child(doc, "f1", text("t4", "four"));
    });
    let theirs = edited(&base, |doc| {
        let target = find_mut(doc, "f1").unwrap();
        target["children"].as_array_mut().unwrap().reverse();
    });
    let mine = edited(&base, |doc| {
        find_mut(doc, "t1").unwrap()["content"] = json!("edited");
    });
    let outcome = run_ok(&base, &mine, &theirs);
    assert_eq!(child_ids(&outcome.merged, "f1"), vec!["t4", "t2", "t1"]);
    assert_eq!(node(&outcome.merged, "t1").unwrap()["content"], "edited");
    assert_eq!(outcome.report.updated_from_theirs, 1);
    assert_eq!(outcome.report.kept_mine_on_conflict, 0);
}

#[test]
fn both_reorder_mine_wins() {
    let base = edited(&sample_base(), |doc| {
        push_child(doc, "f1", text("t4", "four"))
    });
    let reorder = |order: [&'static str; 3]| {
        edited(&base, move |doc| {
            let target = find_mut(doc, "f1").unwrap();
            let current = target["children"].as_array().unwrap().clone();
            let sorted: Vec<_> = order
                .iter()
                .map(|id| current.iter().find(|c| c["id"] == *id).unwrap().clone())
                .collect();
            target["children"] = serde_json::Value::Array(sorted);
        })
    };
    let outcome = run_ok(
        &base,
        &reorder(["t2", "t4", "t1"]),
        &reorder(["t4", "t1", "t2"]),
    );
    assert_eq!(child_ids(&outcome.merged, "f1"), vec!["t2", "t4", "t1"]);
    assert_eq!(outcome.report.kept_mine_on_conflict, 1);
}

#[test]
fn additions_on_both_sides_land_after_their_previous_sibling() {
    let base = sample_base();
    let mine = edited(&base, |doc| insert_child(doc, "f1", 1, text("m1", "mine")));
    let theirs = edited(&base, |doc| push_child(doc, "f1", text("th1", "theirs")));
    let outcome = run_ok(&base, &mine, &theirs);
    assert_eq!(
        child_ids(&outcome.merged, "f1"),
        vec!["t1", "m1", "t2", "th1"]
    );
}
