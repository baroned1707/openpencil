//! Resolved bounds of the anchored nodes of a `codegen_export` result.
//!
//! The html and react targets write `data-op="<nodeId>"` on each element they
//! emit for a node and report the ids they wrote. This module pairs each id
//! with the bounds the layout engine resolves for it: the scene
//! `snapshot_layout` reads, in document px, relative to the top-left corner of
//! the export root that contains the node (so each export root is at 0, 0).

use std::collections::{BTreeMap, BTreeSet, HashMap};

use jian_ops_schema::node::PenNode;
use jian_scene::layout_scene::{LayoutScene, SceneNode};
use op_editor_core::pen_node_ext::PenNodeExt;
use op_editor_core::walkers::find_node;
use op_editor_core::{EditorState, NodeId};
use serde_json::{json, Map, Value};

use super::read_tools::js_number;

/// Anchors of an export, in the order the emitter wrote them, and one line
/// for each anchored id the layout scene has no bounds for.
pub(crate) struct ResolvedAnchors {
    pub entries: Vec<Value>,
    pub warnings: Vec<String>,
}

/// `[{anchor, nodeId, name?, x, y, width, height}]` for `anchored`, the ids
/// an emitter wrote for the export `roots`.
pub(crate) fn resolve_anchors(
    state: &EditorState,
    roots: &[&PenNode],
    anchored: &[String],
) -> ResolvedAnchors {
    let mut bounds: HashMap<String, [f64; 4]> = HashMap::new();
    let mut scenes: HashMap<usize, LayoutScene> = HashMap::new();
    for root in roots {
        let page_index = page_index_of(state, root);
        let scene = scenes
            .entry(page_index)
            .or_insert_with(|| op_pen_loader::editor_state_to_page_layout_scene(state, page_index));
        let found = scene
            .pages
            .get(page_index)
            .and_then(|page| page.find(root.id_str()));
        if let Some(scene_root) = found {
            let origin = scene_root.aggregate_bounds().origin;
            collect_bounds(
                scene_root,
                (f64::from(origin.x), f64::from(origin.y)),
                &mut bounds,
            );
        }
    }
    let mut names = BTreeMap::new();
    for root in roots {
        collect_names(root, &mut names);
    }
    let mut resolved = ResolvedAnchors {
        entries: Vec::with_capacity(anchored.len()),
        warnings: Vec::new(),
    };
    // A node exported both as a root and inside another root (or listed
    // twice) has several elements with the same id. Its bounds can be
    // relative to only one root: the first that holds it.
    let mut seen = BTreeSet::new();
    let mut repeated: Vec<&str> = Vec::new();
    for id in anchored {
        if !seen.insert(id.as_str()) {
            if !repeated.contains(&id.as_str()) {
                repeated.push(id);
            }
            continue;
        }
        let Some([x, y, width, height]) = bounds.get(id).copied() else {
            resolved
                .warnings
                .push(format!("anchor {id} has no resolved bounds"));
            continue;
        };
        let mut entry = Map::new();
        entry.insert("anchor".into(), json!(id));
        entry.insert("nodeId".into(), json!(id));
        if let Some(name) = names.get(id.as_str()) {
            entry.insert("name".into(), json!(name));
        }
        entry.insert("x".into(), js_number(x));
        entry.insert("y".into(), js_number(y));
        entry.insert("width".into(), js_number(width));
        entry.insert("height".into(), js_number(height));
        resolved.entries.push(Value::Object(entry));
    }
    if !repeated.is_empty() {
        resolved.warnings.push(repeated_warning(&repeated));
    }
    resolved
}

/// At most this many repeated ids are named in the warning.
const REPEATED_NAMED: usize = 5;

fn repeated_warning(repeated: &[&str]) -> String {
    let named = repeated[..repeated.len().min(REPEATED_NAMED)].join(", ");
    let more = match repeated.len().saturating_sub(REPEATED_NAMED) {
        0 => String::new(),
        rest => format!(" and {rest} more"),
    };
    format!(
        "{named}{more} appear more than once in the export (a node that is both an export root \
         and inside another root, or listed twice): each is anchored once, with its bounds \
         relative to the first root that holds it"
    )
}

/// Index of the page whose tree holds `root` (0 for a document without pages).
fn page_index_of(state: &EditorState, root: &PenNode) -> usize {
    let Some(id) = NodeId::new_opt(root.id_str()) else {
        return 0;
    };
    state
        .doc
        .pages
        .as_ref()
        .and_then(|pages| {
            pages
                .iter()
                .position(|page| find_node(&page.children, &id).is_some())
        })
        .unwrap_or(0)
}

/// Bounds of `node` and its descendants as `[x, y, width, height]` relative to
/// `origin`. The same `aggregate_bounds` as `snapshot_layout`.
fn collect_bounds(node: &SceneNode, origin: (f64, f64), out: &mut HashMap<String, [f64; 4]>) {
    let rect = node.aggregate_bounds();
    out.entry(node.id.clone()).or_insert([
        f64::from(rect.origin.x) - origin.0,
        f64::from(rect.origin.y) - origin.1,
        f64::from(rect.size.x),
        f64::from(rect.size.y),
    ]);
    for child in &node.children {
        collect_bounds(child, origin, out);
    }
}

fn collect_names<'a>(node: &'a PenNode, out: &mut BTreeMap<&'a str, &'a str>) {
    if let Some(name) = node.base().name.as_deref() {
        out.entry(node.id_str()).or_insert(name);
    }
    for child in node.children().into_iter().flatten() {
        collect_names(child, out);
    }
}
