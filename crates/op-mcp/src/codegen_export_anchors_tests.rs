//! `codegen_export` with `anchors: true`: `data-op` attributes in the html and
//! react targets and the resolved bounds of each anchored node.

use std::collections::BTreeMap;

use op_editor_core::EditorState;
use serde_json::Value;

use super::codegen_export_tool::codegen_export_snapshot;
use super::{snapshot_layout_snapshot, McpTool, ToolErrorCode, ToolOutcome};

/// A page with a flex column that holds a hidden child, a nested row and a
/// named leaf; and a second root.
fn state() -> EditorState {
    let doc = jian_ops_schema::load_str(
        r##"{"version":"1.0.0","pages":[{"id":"p1","name":"Page","children":[
          {"type":"frame","id":"page","name":"Page","x":40,"y":30,"width":300,"height":200,
           "layout":"vertical","gap":10,"children":[
             {"type":"rectangle","id":"a","width":50,"height":20},
             {"type":"frame","id":"ghost","visible":false,"width":50,"height":20,"children":[
               {"type":"rectangle","id":"ghost-child","width":5,"height":5}]},
             {"type":"frame","id":"inner","width":100,"height":40,"layout":"horizontal","gap":4,
              "children":[
                {"type":"rectangle","id":"i1","width":10,"height":10},
                {"type":"rectangle","id":"i2","width":20,"height":20}]},
             {"type":"rectangle","id":"b","name":"Bottom","width":60,"height":10}]},
          {"type":"frame","id":"other","x":500,"y":60,"width":80,"height":40}
        ]}]}"##,
    )
    .expect("fixture")
    .value;
    EditorState::from_document(doc)
}

fn call(state: &EditorState, pairs: &[(&str, &str)]) -> ToolOutcome {
    let args: BTreeMap<String, String> = pairs
        .iter()
        .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
        .collect();
    codegen_export_snapshot(state).call(&args)
}

fn json(outcome: ToolOutcome) -> Value {
    match outcome {
        ToolOutcome::OkJson(text) => serde_json::from_str(&text).expect("json result"),
        other => panic!("expected OkJson, got {other:?}"),
    }
}

/// `(nodeId, x, y, width, height)` of each anchor, in order.
fn bounds(out: &Value) -> Vec<(String, f64, f64, f64, f64)> {
    out["anchors"]
        .as_array()
        .expect("anchors array")
        .iter()
        .map(|a| {
            (
                a["nodeId"].as_str().expect("nodeId").to_string(),
                a["x"].as_f64().expect("x"),
                a["y"].as_f64().expect("y"),
                a["width"].as_f64().expect("width"),
                a["height"].as_f64().expect("height"),
            )
        })
        .collect()
}

#[test]
fn without_anchors_the_result_has_no_anchor_key_and_no_attribute() {
    for framework in ["html", "react"] {
        let plain = json(call(&state(), &[("framework", framework)]));
        let off = json(call(
            &state(),
            &[("framework", framework), ("anchors", "false")],
        ));
        assert_eq!(plain, off, "{framework}: false is the same as absent");
        assert!(plain.get("anchors").is_none(), "{framework}");
        assert!(!plain["code"].as_str().unwrap().contains("data-op="));
    }
}

#[test]
fn html_anchors_carry_bounds_relative_to_their_export_root() {
    let out = json(call(
        &state(),
        &[("framework", "html"), ("anchors", "true")],
    ));
    // Hidden nodes (and their subtree) are not anchored; the root is 0,0;
    // roots are measured from their own origin, not from the page.
    assert_eq!(
        bounds(&out),
        vec![
            ("page".to_string(), 0.0, 0.0, 300.0, 200.0),
            ("a".to_string(), 0.0, 0.0, 50.0, 20.0),
            ("inner".to_string(), 0.0, 60.0, 100.0, 40.0),
            ("i1".to_string(), 0.0, 60.0, 10.0, 10.0),
            ("i2".to_string(), 14.0, 60.0, 20.0, 20.0),
            ("b".to_string(), 0.0, 110.0, 60.0, 10.0),
            ("other".to_string(), 0.0, 0.0, 80.0, 40.0),
        ]
    );
    let first = &out["anchors"][0];
    assert_eq!(first["anchor"], "page");
    assert_eq!(first["name"], "Page");
    // An unnamed node has no `name` key (as in snapshot_layout).
    assert!(out["anchors"][1].get("name").is_none());
    assert_eq!(out["anchors"][5]["name"], "Bottom");
}

#[test]
fn every_anchor_is_an_element_of_the_code_and_the_other_way_round() {
    for framework in ["html", "react"] {
        let out = json(call(
            &state(),
            &[("framework", framework), ("anchors", "true")],
        ));
        let code = out["code"].as_str().unwrap();
        let in_code: Vec<&str> = code
            .split(" data-op=\"")
            .skip(1)
            .map(|rest| &rest[..rest.find('"').unwrap()])
            .collect();
        let listed: Vec<&str> = out["anchors"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| a["anchor"].as_str().unwrap())
            .collect();
        assert_eq!(in_code, listed, "{framework}");
        assert!(!listed.contains(&"ghost") && !listed.contains(&"ghost-child"));
        assert_eq!(out["files"]["component.tsx"].is_null(), framework == "html");
    }
}

#[test]
fn react_anchors_equal_the_html_anchors() {
    let html = json(call(
        &state(),
        &[("framework", "html"), ("anchors", "true")],
    ));
    let react = json(call(
        &state(),
        &[("framework", "react"), ("anchors", "true")],
    ));
    assert_eq!(html["anchors"], react["anchors"]);
}

#[test]
fn a_nested_export_root_is_the_origin_of_its_anchors() {
    let out = json(call(
        &state(),
        &[
            ("framework", "html"),
            ("nodeIds", "inner"),
            ("anchors", "true"),
        ],
    ));
    assert_eq!(
        bounds(&out),
        vec![
            ("inner".to_string(), 0.0, 0.0, 100.0, 40.0),
            ("i1".to_string(), 0.0, 0.0, 10.0, 10.0),
            ("i2".to_string(), 14.0, 0.0, 20.0, 20.0),
        ]
    );
}

#[test]
fn bounds_are_the_snapshot_layout_bounds_minus_the_root_origin() {
    let state = state();
    let args = BTreeMap::from([("maxDepth".to_string(), "64".to_string())]);
    let layout = match snapshot_layout_snapshot(&state).call(&args) {
        ToolOutcome::OkJson(text) => serde_json::from_str::<Value>(&text).unwrap(),
        other => panic!("snapshot_layout: {other:?}"),
    };
    let mut absolute = BTreeMap::new();
    fn walk(entries: &[Value], out: &mut BTreeMap<String, [f64; 4]>) {
        for entry in entries {
            out.insert(
                entry["id"].as_str().unwrap().to_string(),
                ["x", "y", "width", "height"].map(|key| entry[key].as_f64().unwrap()),
            );
            walk(entry["children"].as_array().map_or(&[], Vec::as_slice), out);
        }
    }
    walk(layout["layout"].as_array().unwrap(), &mut absolute);
    let out = json(call(&state, &[("framework", "html"), ("anchors", "true")]));
    let origin = absolute["page"];
    for (id, x, y, width, height) in bounds(&out) {
        let [ax, ay, aw, ah] = absolute[&id];
        let root = if id == "other" {
            absolute["other"]
        } else {
            origin
        };
        assert_eq!(
            (x, y, width, height),
            (ax - root[0], ay - root[1], aw, ah),
            "{id}"
        );
    }
}

#[test]
fn anchors_are_refused_for_a_target_without_them() {
    for framework in [
        "react-tailwind",
        "vue",
        "svelte",
        "flutter",
        "swiftui",
        "compose",
        "react-native",
        "css-variables",
    ] {
        match call(&state(), &[("framework", framework), ("anchors", "true")]) {
            ToolOutcome::Err(ToolErrorCode::InvalidArgument, message) => {
                assert!(
                    message.contains("anchors") && message.contains("html"),
                    "{message}"
                );
            }
            other => panic!("{framework}: expected InvalidArgument, got {other:?}"),
        }
    }
    // The default target is react-tailwind.
    assert!(matches!(
        call(&state(), &[("anchors", "true")]),
        ToolOutcome::Err(ToolErrorCode::InvalidArgument, _)
    ));
    // `false` is fine everywhere.
    assert!(matches!(
        call(&state(), &[("framework", "vue"), ("anchors", "false")]),
        ToolOutcome::OkJson(_)
    ));
}

#[test]
fn an_unreadable_anchors_value_is_refused() {
    assert!(matches!(
        call(&state(), &[("framework", "html"), ("anchors", "yes")]),
        ToolOutcome::Err(ToolErrorCode::InvalidArgument, _)
    ));
}

/// A frame that holds an instance (`ref`) of a component on another page.
fn state_with_instance() -> EditorState {
    let doc = jian_ops_schema::load_str(
        r##"{"version":"1.0.0","pages":[
          {"id":"p1","name":"Page","children":[
            {"type":"frame","id":"card","name":"Card","x":0,"y":0,"width":200,"height":100,
             "layout":"vertical","children":[
               {"type":"ref","id":"cta","ref":"btn","width":120,"height":40}]}]},
          {"id":"p2","name":"Components","children":[
            {"type":"frame","id":"btn","name":"Button","reusable":true,"width":120,"height":40,
             "children":[{"type":"text","id":"btn-label","content":"Buy","width":40,"height":16}]}]}
        ]}"##,
    )
    .expect("fixture")
    .value;
    EditorState::from_document(doc)
}

#[test]
fn an_instance_is_anchored_but_its_expanded_children_are_not() {
    for framework in ["html", "react"] {
        let out = json(call(
            &state_with_instance(),
            &[
                ("framework", framework),
                ("nodeIds", "card"),
                ("anchors", "true"),
            ],
        ));
        let code = out["code"].as_str().unwrap();
        assert!(!code.contains("btn-label"), "{framework}: {code}");
        assert!(out.get("warnings").is_none(), "{framework}: {out}");
        let ids: Vec<String> = bounds(&out).into_iter().map(|b| b.0).collect();
        assert_eq!(ids, ["card", "cta"], "{framework}");
        // Resolved against the engine: the instance sits inside the card.
        let cta = bounds(&out)[1].clone();
        assert_eq!((cta.1, cta.2), (0.0, 0.0), "{framework}");
        assert!(cta.3 > 0.0 && cta.4 > 0.0, "{framework}: {cta:?}");
    }
}

#[test]
fn an_anchored_id_without_scene_bounds_is_named_in_a_warning_not_listed() {
    let state = state();
    let page = &state.doc.pages.as_ref().expect("pages")[0];
    let root = &page.children[0];
    let resolved = super::codegen_export_anchors::resolve_anchors(
        &state,
        &[root],
        &["a".to_string(), "no-such-node".to_string()],
    );
    assert_eq!(resolved.entries.len(), 1);
    assert_eq!(resolved.entries[0]["nodeId"], "a");
    assert_eq!(
        resolved.warnings,
        ["anchor no-such-node has no resolved bounds"]
    );
}

#[test]
fn a_node_exported_as_a_root_and_inside_another_root_is_anchored_once_with_a_warning() {
    let out = json(call(
        &state(),
        &[
            ("framework", "html"),
            ("nodeIds", "page,inner"),
            ("anchors", "true"),
        ],
    ));
    // `inner` has two elements (inside `page`, and as a root) but one anchor:
    // the bounds relative to the first root that holds it, `page`.
    let inner: Vec<_> = bounds(&out)
        .into_iter()
        .filter(|entry| entry.0 == "inner")
        .collect();
    assert_eq!(inner, vec![("inner".to_string(), 0.0, 60.0, 100.0, 40.0)]);
    let i1 = bounds(&out)
        .into_iter()
        .filter(|entry| entry.0 == "i1")
        .count();
    assert_eq!(i1, 1);
    // One warning names the repeated nodes (the root and its descendants).
    let warnings = out["warnings"].as_array().expect("warnings");
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    let warning = warnings[0].as_str().unwrap();
    assert!(warning.contains("inner, i1, i2"), "{warning}");
    assert!(warning.contains("more than once"), "{warning}");
}
