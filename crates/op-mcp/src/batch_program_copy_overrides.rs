//! `descendants` overrides for `C()`: keys are SOURCE id paths relative to
//! the copied root ("title", "row/label"). Applied to the serialized clone
//! BEFORE fresh ids are minted, so nothing depends on the new ids.
//!
//! Matching follows `find_node_by_path` (the resolver behind `R()` / `U()`
//! paths): the first segment is searched at ANY depth under the copied
//! root, every later segment must be a DIRECT child of the previous match,
//! and each segment goes through `lookup_id` (alias wins). Unlike `K()`
//! (flat ids, root may be a key, unmatched keys ignored), the copied root
//! cannot be a key and an unmatched key is an error.

use std::collections::BTreeMap;

use serde_json::Value;

use super::batch_program::Result;
use super::batch_program_error::ProgramError;
use super::batch_program_resolve::lookup_id;

/// Keys a descendant override may not touch: they change the tree shape
/// or identity, which a property override cannot express safely.
const STRUCTURAL_KEYS: [&str; 3] = ["id", "children", "type"];

/// How many paths the "available" hint of a miss lists before summarising.
const AVAILABLE_LIST_CAP: usize = 20;

/// Merge every `overrides` entry into the matching descendant of `root`.
/// `alias` maps ids the program authored earlier to their final ids, so a
/// key may be either a live id or an authored one. `null` and `{}` are a
/// no-op.
pub(crate) fn apply_descendant_overrides(
    root: &mut Value,
    overrides: &Value,
    alias: &BTreeMap<String, String>,
) -> Result<()> {
    if overrides.is_null() || overrides.as_object().is_some_and(|map| map.is_empty()) {
        return Ok(());
    }
    if root.get("type").and_then(Value::as_str) == Some("ref") {
        return Err(ProgramError::Rejected(
            "C() descendants on a copy of a ref instance is not supported yet; update the instance with U()"
                .into(),
        ));
    }
    let Some(map) = overrides.as_object() else {
        return Err(ProgramError::Syntax(
            "C() descendants must be an object keyed by id path".into(),
        ));
    };
    for (path, patch) in map {
        let Some(patch) = patch.as_object() else {
            return Err(ProgramError::Syntax(format!(
                "C() descendants[{path}] must be an object of properties"
            )));
        };
        if let Some(key) = STRUCTURAL_KEYS.iter().find(|key| patch.contains_key(**key)) {
            return Err(ProgramError::Rejected(format!(
                "C() descendants[{path}].{key}: changing id, type or children is not supported yet"
            )));
        }
        let Some(indices) = locate(root, path, alias) else {
            return Err(ProgramError::NotFound(format!(
                "C() descendants key {path:?} matches no node under the copied root; available: {}",
                available_paths(root)
            )));
        };
        let object = follow_mut(root, &indices)
            .as_object_mut()
            // Every node comes from `serde_json::to_value` of a `PenNode`,
            // which is always a JSON object.
            .expect("a node serializes to an object");
        for (key, value) in patch {
            object.insert(key.clone(), value.clone());
        }
    }
    Ok(())
}

/// `Value` twin of `find_node_by_path`, returned as child indices from
/// `root` so the match can be re-walked mutably.
fn locate(root: &Value, path: &str, alias: &BTreeMap<String, String>) -> Option<Vec<usize>> {
    let mut segments = path.split('/');
    let first = lookup_id(segments.next()?, alias);
    let mut indices = find_deep(root, &first)?;
    let mut current = follow(root, &indices);
    for segment in segments {
        let id = lookup_id(segment, alias);
        let index = children(current)
            .iter()
            .position(|child| id_of(child) == Some(&id))?;
        indices.push(index);
        current = &children(current)[index];
    }
    Some(indices)
}

/// Depth-first search below `node` (never `node` itself) for the child
/// index path of the node whose id is `id`.
fn find_deep(node: &Value, id: &str) -> Option<Vec<usize>> {
    for (index, child) in children(node).iter().enumerate() {
        if id_of(child) == Some(id) {
            return Some(vec![index]);
        }
        if let Some(mut rest) = find_deep(child, id) {
            rest.insert(0, index);
            return Some(rest);
        }
    }
    None
}

fn follow<'a>(node: &'a Value, indices: &[usize]) -> &'a Value {
    indices
        .iter()
        .fold(node, |current, index| &children(current)[*index])
}

fn follow_mut<'a>(node: &'a mut Value, indices: &[usize]) -> &'a mut Value {
    indices
        .iter()
        .fold(node, |current, index| &mut current["children"][*index])
}

fn children(node: &Value) -> &[Value] {
    node.get("children")
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

fn id_of(node: &Value) -> Option<&str> {
    node.get("id").and_then(Value::as_str)
}

/// The `available:` hint of a miss: every descendant path (with its name
/// when it has one), capped so a large card does not flood the error.
fn available_paths(root: &Value) -> String {
    let mut all = Vec::new();
    collect_paths(root, "", &mut all);
    let hidden = all.len().saturating_sub(AVAILABLE_LIST_CAP);
    all.truncate(AVAILABLE_LIST_CAP);
    if hidden > 0 {
        all.push(format!("... {hidden} more"));
    }
    all.join(", ")
}

/// Append `path` or `path ("Name")` for every descendant of `node`.
fn collect_paths(node: &Value, prefix: &str, out: &mut Vec<String>) {
    for child in children(node) {
        let Some(id) = id_of(child) else {
            continue;
        };
        let path = if prefix.is_empty() {
            id.to_string()
        } else {
            format!("{prefix}/{id}")
        };
        match child.get("name").and_then(Value::as_str) {
            Some(name) => out.push(format!("{path} ({name:?})")),
            None => out.push(path.clone()),
        }
        collect_paths(child, &path, out);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use serde_json::{json, Value};

    use super::{apply_descendant_overrides, ProgramError};

    fn card() -> serde_json::Value {
        json!({"id":"c1","type":"frame","children":[
            {"id":"t1","type":"text","content":"Hi"},
            {"id":"row","type":"frame","children":[{"id":"t2","type":"text","content":"Deep"}]}
        ]})
    }

    #[test]
    fn literal_id_and_nested_path_apply() {
        let mut value = card();
        let overrides = json!({"t1":{"content":"Bonjour"},"row/t2":{"content":"Profond"}});
        apply_descendant_overrides(&mut value, &overrides, &BTreeMap::new()).unwrap();
        assert_eq!(value["children"][0]["content"], "Bonjour");
        assert_eq!(value["children"][1]["children"][0]["content"], "Profond");
    }

    #[test]
    fn authored_ids_resolve_through_the_alias_table() {
        let mut value = card();
        let alias = BTreeMap::from([("title".to_string(), "t1".to_string())]);
        apply_descendant_overrides(&mut value, &json!({"title":{"content":"Salut"}}), &alias)
            .unwrap();
        assert_eq!(value["children"][0]["content"], "Salut");
    }

    #[test]
    fn an_unknown_key_errors_and_names_the_available_paths() {
        let mut value = card();
        let error = apply_descendant_overrides(
            &mut value,
            &json!({"nope":{"content":"x"}}),
            &BTreeMap::new(),
        )
        .unwrap_err()
        .to_string();
        assert!(
            error.contains("nope") && error.contains("t1") && error.contains("row/t2"),
            "{error}"
        );
    }

    #[test]
    fn the_first_segment_matches_at_any_depth() {
        let mut value = card();
        let overrides = json!({"t2":{"content":"Profond"}});
        apply_descendant_overrides(&mut value, &overrides, &BTreeMap::new()).unwrap();
        assert_eq!(value["children"][1]["children"][0]["content"], "Profond");
    }

    #[test]
    fn later_segments_must_be_direct_children() {
        let fixture = || {
            json!({"id":"c1","type":"frame","children":[
                {"id":"row","type":"frame","children":[
                    {"id":"inner","type":"frame","children":[
                        {"id":"t3","type":"text","content":"Deep"}
                    ]}
                ]}
            ]})
        };
        let alias = BTreeMap::new();
        let mut value = fixture();
        let skipping = json!({"row/t3":{"content":"x"}});
        assert!(apply_descendant_overrides(&mut value, &skipping, &alias).is_err());
        assert_eq!(value, fixture(), "a miss changes nothing");
        let direct = json!({"row/inner/t3":{"content":"Profond"}});
        apply_descendant_overrides(&mut value, &direct, &alias).unwrap();
        let deep = &value["children"][0]["children"][0]["children"][0];
        assert_eq!(deep["content"], "Profond");
        let single = json!({"t3":{"content":"Encore"}});
        apply_descendant_overrides(&mut value, &single, &alias).unwrap();
        let deep = &value["children"][0]["children"][0]["children"][0];
        assert_eq!(deep["content"], "Encore");
    }

    #[test]
    fn empty_path_segments_are_errors() {
        for key in ["", "/t1", "row//t2", "row/"] {
            let mut value = card();
            let overrides = json!({ key: {"content":"x"} });
            let result = apply_descendant_overrides(&mut value, &overrides, &BTreeMap::new());
            assert!(result.is_err(), "{key:?} must not match");
        }
    }

    #[test]
    fn an_alias_wins_over_a_literal_id_like_the_sibling_resolvers() {
        let mut value = json!({"id":"c1","type":"frame","children":[
            {"id":"a","type":"text","content":"literal"},
            {"id":"b","type":"text","content":"aliased"}
        ]});
        let alias = BTreeMap::from([("a".to_string(), "b".to_string())]);
        apply_descendant_overrides(&mut value, &json!({"a":{"content":"x"}}), &alias).unwrap();
        assert_eq!(value["children"][0]["content"], "literal");
        assert_eq!(value["children"][1]["content"], "x");
    }

    #[test]
    fn structural_keys_are_refused() {
        for key in ["id", "children", "type"] {
            let mut value = card();
            let overrides = json!({"t1": {key: "x"}});
            let error =
                apply_descendant_overrides(&mut value, &overrides, &BTreeMap::new()).unwrap_err();
            assert!(
                matches!(error, ProgramError::Rejected(_)),
                "{key}: {error:?}"
            );
            assert!(
                error.to_string().contains("not supported yet"),
                "{key}: {error}"
            );
        }
    }

    #[test]
    fn a_ref_root_is_refused() {
        let mut value = json!({"id":"r","type":"ref","ref":"comp"});
        let error =
            apply_descendant_overrides(&mut value, &json!({"t":{"content":"x"}}), &BTreeMap::new())
                .unwrap_err();
        assert!(matches!(error, ProgramError::Rejected(_)), "{error:?}");
        assert!(error.to_string().contains("ref instance"), "{error}");
    }

    #[test]
    fn null_and_empty_descendants_are_a_no_op_even_on_a_ref_root() {
        for overrides in [Value::Null, json!({})] {
            let mut normal = card();
            apply_descendant_overrides(&mut normal, &overrides, &BTreeMap::new()).unwrap();
            assert_eq!(normal, card());
            let reference = json!({"id":"r","type":"ref","ref":"comp"});
            let mut value = reference.clone();
            apply_descendant_overrides(&mut value, &overrides, &BTreeMap::new()).unwrap();
            assert_eq!(value, reference);
        }
    }

    #[test]
    fn the_available_list_shows_names_and_caps_at_twenty() {
        let children: Vec<Value> = (0..25)
            .map(|index| json!({"id": format!("k{index}"), "type": "text", "name": format!("Name {index}")}))
            .collect();
        let mut value = json!({"id":"c1","type":"frame","children": children});
        let error = apply_descendant_overrides(
            &mut value,
            &json!({"nope":{"content":"x"}}),
            &BTreeMap::new(),
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains("k0 (\"Name 0\")"), "{error}");
        assert!(error.contains("k19") && !error.contains("k20"), "{error}");
        assert!(error.contains("... 5 more"), "{error}");
    }
}
