//! Builders and helpers shared by the typed-merge tests.

use jian_ops_schema::PenDocument;
use serde_json::{json, Value};

use super::{merge, MergeAbort, MergeOutcome};

/// Parse a JSON value as a document.
pub(super) fn parse(value: Value) -> PenDocument {
    serde_json::from_value(value).expect("fixture parses as a PenDocument")
}

pub(super) fn text(id: &str, content: &str) -> Value {
    json!({"type": "text", "id": id, "content": content})
}

pub(super) fn frame(id: &str, children: Vec<Value>) -> Value {
    json!({"type": "frame", "id": id, "children": children})
}

pub(super) fn page(id: &str, children: Vec<Value>) -> Value {
    json!({"id": id, "name": format!("Page {id}"), "children": children})
}

pub(super) fn doc_of(pages: Vec<Value>) -> Value {
    json!({"version": "1.0", "pages": pages, "children": []})
}

/// Merge clones of the three documents.
pub(super) fn run(
    base: &PenDocument,
    mine: &PenDocument,
    theirs: &PenDocument,
) -> Result<MergeOutcome, MergeAbort> {
    merge(base.clone(), mine.clone(), theirs.clone())
}

pub(super) fn run_ok(base: &PenDocument, mine: &PenDocument, theirs: &PenDocument) -> MergeOutcome {
    run(base, mine, theirs).expect("merge succeeds")
}

/// Edit a document through its JSON form.
pub(super) fn edited(doc: &PenDocument, edit: impl FnOnce(&mut Value)) -> PenDocument {
    let mut value = serde_json::to_value(doc).expect("serialize");
    edit(&mut value);
    parse(value)
}

/// Path of `(key, index)` steps from `value` down to the object with `id`.
fn path_to(value: &Value, id: &str) -> Option<Vec<(&'static str, usize)>> {
    if value.get("id").and_then(Value::as_str) == Some(id) {
        return Some(Vec::new());
    }
    for key in ["pages", "children"] {
        if let Some(items) = value.get(key).and_then(Value::as_array) {
            for (index, item) in items.iter().enumerate() {
                if let Some(mut rest) = path_to(item, id) {
                    rest.insert(0, (key, index));
                    return Some(rest);
                }
            }
        }
    }
    None
}

/// Find the node (or page) object with `id` anywhere in `value`.
pub(super) fn find_mut<'a>(value: &'a mut Value, id: &str) -> Option<&'a mut Value> {
    let path = path_to(value, id)?;
    let mut current = value;
    for (key, index) in path {
        current = &mut current[key][index];
    }
    Some(current)
}

/// The node object with `id` in a document.
pub(super) fn node(doc: &PenDocument, id: &str) -> Option<Value> {
    let mut value = serde_json::to_value(doc).expect("serialize");
    find_mut(&mut value, id).map(|found| found.clone())
}

/// Ids of the children of container `id` (a page or a node), in order.
pub(super) fn child_ids(doc: &PenDocument, id: &str) -> Vec<String> {
    node(doc, id)
        .and_then(|found| found.get("children").cloned())
        .and_then(|children| children.as_array().cloned())
        .map(|children| {
            children
                .iter()
                .filter_map(|child| child.get("id").and_then(Value::as_str).map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

/// Append `child` to the children of container `parent`.
pub(super) fn push_child(value: &mut Value, parent: &str, child: Value) {
    let target = find_mut(value, parent).expect("parent exists");
    let map = target.as_object_mut().expect("object");
    map.entry("children")
        .or_insert_with(|| json!([]))
        .as_array_mut()
        .expect("children array")
        .push(child);
}

/// Insert `child` at `index` in the children of `parent`.
pub(super) fn insert_child(value: &mut Value, parent: &str, index: usize, child: Value) {
    let target = find_mut(value, parent).expect("parent exists");
    target["children"]
        .as_array_mut()
        .expect("children array")
        .insert(index, child);
}

/// Remove the node `id` from its parent.
pub(super) fn remove_node(value: &mut Value, id: &str) {
    fn walk(value: &mut Value, id: &str) -> bool {
        let Value::Object(map) = value else {
            return false;
        };
        for key in ["pages", "children"] {
            if let Some(Value::Array(items)) = map.get_mut(key) {
                if let Some(position) = items
                    .iter()
                    .position(|item| item.get("id").and_then(Value::as_str) == Some(id))
                {
                    items.remove(position);
                    return true;
                }
                for item in items {
                    if walk(item, id) {
                        return true;
                    }
                }
            }
        }
        false
    }
    assert!(walk(value, id), "node {id} exists");
}

/// Every id in the document (nodes only), for uniqueness checks.
pub(super) fn all_node_ids(doc: &PenDocument) -> Vec<String> {
    fn walk(value: &Value, out: &mut Vec<String>) {
        if let Some(children) = value.get("children").and_then(Value::as_array) {
            for child in children {
                if let Some(id) = child.get("id").and_then(Value::as_str) {
                    out.push(id.to_owned());
                }
                walk(child, out);
            }
        }
    }
    let value = serde_json::to_value(doc).expect("serialize");
    let mut out = Vec::new();
    walk(&value, &mut out);
    for page in value
        .get("pages")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        walk(page, &mut out);
    }
    out
}

/// A small realistic base: two pages, nested frames, a component master with
/// an instance, an empty `children: []`, variables and themes.
pub(super) fn sample_base() -> PenDocument {
    let mut value = doc_of(vec![
        page(
            "p1",
            vec![
                frame("f1", vec![text("t1", "one"), text("t2", "two")]),
                frame("f2", vec![text("t3", "three")]),
                json!({"type": "frame", "id": "empty", "children": []}),
            ],
        ),
        page(
            "p2",
            vec![
                json!({"type": "frame", "id": "master", "reusable": true,
                       "children": [text("mt", "master text")]}),
                json!({"type": "ref", "id": "inst", "ref": "master"}),
            ],
        ),
    ]);
    value["themes"] = json!({"Mode": ["Light", "Dark"]});
    value["variables"] = json!({
        "--bg": {"type": "color", "value": "#ffffff"},
        "--fg": {"type": "color", "value": "#000000"}
    });
    parse(value)
}
