//! Identity laws, commutativity of disjoint edits, idempotence, top-level
//! fields, pages and aborts on invalid input.

use serde_json::json;

use super::test_support::*;
use super::{merge, MergeAbort};

#[test]
fn merging_an_untouched_mine_yields_theirs() {
    let base = sample_base();
    let theirs = edited(&base, |doc| {
        find_mut(doc, "t1").unwrap()["content"] = json!("one, edited");
        push_child(doc, "f2", text("t9", "new"));
    });
    let outcome = run_ok(&base, &base, &theirs);
    assert_eq!(outcome.merged, theirs);
    assert_eq!(outcome.report.added_from_theirs, 1);
    assert_eq!(outcome.report.updated_from_theirs, 1);
    assert_eq!(outcome.report.kept_mine_on_conflict, 0);
}

#[test]
fn merging_an_untouched_theirs_yields_mine() {
    let base = sample_base();
    let mine = edited(&base, |doc| {
        find_mut(doc, "t2").unwrap()["content"] = json!("two, edited");
        remove_node(doc, "t3");
    });
    let outcome = run_ok(&base, &mine, &base);
    assert_eq!(outcome.merged, mine);
    assert!(outcome.report.is_noop(), "{:?}", outcome.report);
}

#[test]
fn identical_edits_merge_to_the_same_document() {
    let base = sample_base();
    let edit = edited(&base, |doc| {
        find_mut(doc, "t1").unwrap()["content"] = json!("same");
        push_child(doc, "p2", text("shared", "added twice"));
    });
    let outcome = run_ok(&base, &edit, &edit);
    assert_eq!(outcome.merged, edit);
    assert!(outcome.report.remapped_ids.is_empty());
    assert_eq!(outcome.report.kept_mine_on_conflict, 0);
}

#[test]
fn all_three_equal_is_a_no_op() {
    let base = sample_base();
    let outcome = run_ok(&base, &base, &base);
    assert_eq!(outcome.merged, base);
    assert!(outcome.report.is_noop());
}

#[test]
fn disjoint_edits_commute() {
    let base = sample_base();
    let mine = edited(&base, |doc| {
        find_mut(doc, "t1").unwrap()["content"] = json!("mine edit");
    });
    let theirs = edited(&base, |doc| {
        push_child(doc, "p1", frame("F1", vec![text("F1t", "inside F1")]));
    });
    let forward = run_ok(&base, &mine, &theirs);
    let backward = run_ok(&base, &theirs, &mine);
    assert_eq!(forward.merged, backward.merged);
    assert_eq!(node(&forward.merged, "t1").unwrap()["content"], "mine edit");
    assert_eq!(child_ids(&forward.merged, "F1"), vec!["F1t"]);
    assert_eq!(child_ids(&forward.merged, "p1").last().unwrap(), "F1");
    assert_eq!(forward.report.added_from_theirs, 2);
}

#[test]
fn merging_a_merge_again_changes_nothing() {
    let base = sample_base();
    let mine = edited(&base, |doc| {
        find_mut(doc, "t1").unwrap()["content"] = json!("mine");
        push_child(doc, "f1", text("m1", "mine only"));
    });
    let theirs = edited(&base, |doc| {
        find_mut(doc, "t3").unwrap()["content"] = json!("theirs");
        push_child(doc, "f2", text("th1", "theirs only"));
    });
    let merged = run_ok(&base, &mine, &theirs).merged;
    // Re-applying the same disk state to the merged document is a no-op.
    assert_eq!(run_ok(&base, &merged, &theirs).merged, merged);
    // And once THEIRS is the new base nothing is left to take.
    let again = run_ok(&theirs, &merged, &theirs);
    assert_eq!(again.merged, merged);
    assert!(again.report.is_noop(), "{:?}", again.report);
}

#[test]
fn page_added_by_theirs_and_renamed_by_mine_both_apply() {
    let base = sample_base();
    let mine = edited(&base, |doc| {
        find_mut(doc, "p1").unwrap()["name"] = json!("Renamed");
    });
    let theirs = edited(&base, |doc| {
        doc["pages"]
            .as_array_mut()
            .unwrap()
            .push(page("p3", vec![text("p3t", "on the new page")]));
    });
    let merged = run_ok(&base, &mine, &theirs).merged;
    let pages = merged.pages.as_ref().unwrap();
    let ids: Vec<&str> = pages.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids, ["p1", "p2", "p3"]);
    assert_eq!(pages[0].name, "Renamed");
    assert_eq!(child_ids(&merged, "p3"), vec!["p3t"]);
}

#[test]
fn page_deleted_by_theirs_is_dropped_when_mine_left_it_alone() {
    let base = sample_base();
    let theirs = edited(&base, |doc| remove_node(doc, "p2"));
    let outcome = run_ok(&base, &base, &theirs);
    assert_eq!(outcome.merged, theirs);
    assert!(node(&outcome.merged, "inst").is_none());
    assert_eq!(outcome.report.deleted_from_theirs, 3);
}

#[test]
fn page_deleted_by_mine_while_theirs_edited_inside_is_kept() {
    let base = sample_base();
    let mine = edited(&base, |doc| remove_node(doc, "p1"));
    let theirs = edited(&base, |doc| {
        find_mut(doc, "t1").unwrap()["content"] = json!("theirs edit");
    });
    let outcome = run_ok(&base, &mine, &theirs);
    let merged = outcome.merged;
    assert_eq!(merged.pages.as_ref().unwrap().len(), 2);
    assert_eq!(node(&merged, "t1").unwrap()["content"], "theirs edit");
    // The edited text and the ancestors kept to hold it; its untouched
    // sibling stays deleted.
    assert!(node(&merged, "t2").is_none());
    assert_eq!(outcome.report.deleted_vs_modified_kept, 3);
}

#[test]
fn variables_and_themes_merge_by_key() {
    let base = sample_base();
    let mine = edited(&base, |doc| {
        doc["variables"]["--fg"] = json!({"type": "color", "value": "#111111"});
        doc["variables"]["--mine"] = json!({"type": "number", "value": 4});
    });
    let theirs = edited(&base, |doc| {
        doc["variables"]["--fg"] = json!({"type": "color", "value": "#222222"});
        doc["variables"]["--theirs"] = json!({"type": "number", "value": 8});
        doc["variables"].as_object_mut().unwrap().remove("--bg");
        doc["themes"]["Density"] = json!(["Compact", "Roomy"]);
    });
    let outcome = run_ok(&base, &mine, &theirs);
    let variables = outcome.merged.variables.as_ref().unwrap();
    let names: Vec<&str> = variables.keys().map(String::as_str).collect();
    assert_eq!(names, ["--fg", "--mine", "--theirs"]);
    let fg = serde_json::to_value(&variables["--fg"]).unwrap();
    assert_eq!(fg["value"], "#111111", "MINE wins a same-key conflict");
    assert_eq!(outcome.report.kept_mine_on_conflict, 1);
    assert!(outcome
        .merged
        .themes
        .as_ref()
        .unwrap()
        .contains_key("Density"));
}

#[test]
fn top_level_fields_merge_per_field() {
    let base = sample_base();
    let mine = edited(&base, |doc| doc["name"] = json!("Mine name"));
    let theirs = edited(&base, |doc| {
        doc["id"] = json!("com.example.app");
        doc["name"] = json!("Their name");
    });
    let outcome = run_ok(&base, &mine, &theirs);
    assert_eq!(outcome.merged.name.as_deref(), Some("Mine name"));
    assert_eq!(outcome.merged.id.as_deref(), Some("com.example.app"));
    assert_eq!(outcome.report.kept_mine_on_conflict, 1);
}

#[test]
fn abort_on_duplicate_id_in_an_input() {
    let base = sample_base();
    let broken = edited(&base, |doc| push_child(doc, "p1", text("t1", "duplicate")));
    for (b, m, t, side) in [
        (&broken, &base, &base, "base"),
        (&base, &broken, &base, "mine"),
        (&base, &base, &broken, "theirs"),
    ] {
        match run(b, m, t) {
            Err(MergeAbort::DuplicateId { side: found, id }) => {
                assert_eq!(found, side);
                assert_eq!(id, "t1");
            }
            other => panic!("expected DuplicateId on {side}, got {other:?}"),
        }
    }
}

#[test]
fn abort_when_a_node_cannot_hold_children() {
    // THEIRS turns a frame into text while MINE adds a child to it.
    let base = sample_base();
    let mine = edited(&base, |doc| push_child(doc, "f2", text("kid", "new")));
    let theirs = edited(&base, |doc| {
        let target = find_mut(doc, "f2").unwrap();
        *target = text("f2", "now a text");
    });
    let result = run(&base, &mine, &theirs);
    assert!(
        matches!(result, Err(MergeAbort::InvalidResult(_))),
        "{result:?}"
    );
}

#[test]
fn owned_merge_matches_cloned_merge() {
    let base = sample_base();
    let theirs = edited(&base, |doc| push_child(doc, "p1", text("z", "z")));
    let owned = merge(base.clone(), base.clone(), theirs.clone()).unwrap();
    assert_eq!(owned.merged, theirs);
}
