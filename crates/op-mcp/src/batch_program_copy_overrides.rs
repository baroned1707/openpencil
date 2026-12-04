//! `descendants` overrides for `C()`: keys are SOURCE id paths relative to
//! the copied root ("title", "row/label"). Applied to the serialized clone
//! BEFORE fresh ids are minted, so nothing depends on the new ids.

use std::collections::BTreeMap;

use serde_json::Value;

use super::batch_program_error::ProgramError;

type Result<T> = std::result::Result<T, ProgramError>;

/// Keys a descendant override may not touch: they change the tree shape
/// or identity, which a property override cannot express safely.
const STRUCTURAL: [&str; 3] = ["id", "children", "type"];

/// Merge every `overrides` entry into the matching descendant of `root`.
/// `alias` maps ids the program authored earlier to their final ids, so a
/// key may be either a live id or an authored one.
pub(crate) fn apply_descendant_overrides(
    root: &mut Value,
    overrides: &Value,
    alias: &BTreeMap<String, String>,
) -> Result<()> {
    if root.get("type").and_then(Value::as_str) == Some("ref") {
        return Err(ProgramError::InvalidNode(
            "descendants on a copy of a ref instance is not supported yet; update the instance with U()"
                .into(),
        ));
    }
    let Some(map) = overrides.as_object() else {
        return Err(ProgramError::Syntax(
            "descendants must be an object keyed by id path".into(),
        ));
    };
    for (path, patch) in map {
        let Some(patch) = patch.as_object() else {
            return Err(ProgramError::Syntax(format!(
                "descendants[{path}] must be an object of properties"
            )));
        };
        if let Some(key) = STRUCTURAL.iter().find(|key| patch.contains_key(**key)) {
            return Err(ProgramError::InvalidNode(format!(
                "descendants[{path}].{key}: changing id, type or children is not supported yet"
            )));
        }
        let segments: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
        let target = if segments.is_empty() {
            None
        } else {
            find_mut(root, &segments, alias)
        };
        let Some(target) = target else {
            let mut available = Vec::new();
            collect_paths(root, "", &mut available);
            return Err(ProgramError::NotFound(format!(
                "descendants key {path:?} matches no node under the copied root; available: {}",
                available.join(", ")
            )));
        };
        let object = target
            .as_object_mut()
            .expect("a node serializes to an object");
        for (key, value) in patch {
            object.insert(key.clone(), value.clone());
        }
    }
    Ok(())
}

fn find_mut<'a>(
    node: &'a mut Value,
    segments: &[&str],
    alias: &BTreeMap<String, String>,
) -> Option<&'a mut Value> {
    let Some((head, rest)) = segments.split_first() else {
        return Some(node);
    };
    let aliased = alias.get(*head).map(String::as_str);
    let child = node
        .get_mut("children")?
        .as_array_mut()?
        .iter_mut()
        .find(|child| match child.get("id").and_then(Value::as_str) {
            Some(id) => id == *head || Some(id) == aliased,
            None => false,
        })?;
    find_mut(child, rest, alias)
}

fn collect_paths(node: &Value, prefix: &str, out: &mut Vec<String>) {
    let Some(children) = node.get("children").and_then(Value::as_array) else {
        return;
    };
    for child in children {
        let Some(id) = child.get("id").and_then(Value::as_str) else {
            continue;
        };
        let path = if prefix.is_empty() {
            id.to_string()
        } else {
            format!("{prefix}/{id}")
        };
        out.push(path.clone());
        collect_paths(child, &path, out);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use serde_json::json;

    use super::apply_descendant_overrides;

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
    fn structural_keys_are_refused() {
        for key in ["id", "children", "type"] {
            let mut value = card();
            let overrides = json!({"t1": {key: "x"}});
            let error = apply_descendant_overrides(&mut value, &overrides, &BTreeMap::new())
                .unwrap_err()
                .to_string();
            assert!(error.contains("not supported yet"), "{key}: {error}");
        }
    }

    #[test]
    fn a_ref_root_is_refused() {
        let mut value = json!({"id":"r","type":"ref","ref":"comp"});
        let error =
            apply_descendant_overrides(&mut value, &json!({"t":{"content":"x"}}), &BTreeMap::new())
                .unwrap_err()
                .to_string();
        assert!(error.contains("ref"), "{error}");
    }
}
