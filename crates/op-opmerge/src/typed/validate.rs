//! Final checks. Any failure aborts the merge; the caller keeps its document.

use std::collections::HashSet;

use jian_ops_schema::PenDocument;

use super::node_access;
use super::report::MergeAbort;
use super::tree_index::{ParentKey, SideIndex};

/// A reference that does not resolve: `(kind, holder, target)`.
pub(crate) type DanglingRef = (&'static str, String, String);

/// Every reference in `index` whose target is missing. Real files carry stale
/// references, so the merge only forbids NEW ones (see [`check_merged`]).
///
/// Checked: `ref` targets, `sticky_children` (must be direct children), route
/// page ids and conversion node ids.
pub(crate) fn dangling_refs(index: &SideIndex) -> HashSet<DanglingRef> {
    let mut out = HashSet::new();
    for (id, slot) in &index.nodes {
        if let Some(instance) = node_access::ref_node(&slot.shell) {
            if !index.nodes.contains_key(&instance.target) {
                out.insert(("ref", id.clone(), instance.target.clone()));
            }
        }
        if let Some(container) = node_access::container(&slot.shell) {
            if let Some(sticky) = &container.sticky_children {
                let children = index.lists.get(&ParentKey::Node(id.clone()));
                for child in sticky {
                    if !children.is_some_and(|list| list.contains(child)) {
                        out.insert(("sticky", id.clone(), child.clone()));
                    }
                }
            }
        }
    }
    if let Some(routes) = &index.doc.routes {
        for (path, spec) in &routes.routes {
            if !index.pages.iter().any(|page| page.id == spec.page_id) {
                out.insert(("route", path.clone(), spec.page_id.clone()));
            }
        }
    }
    if let Some(conversion) = &index.doc.conversion {
        for entry in &conversion.entries {
            if let Some(node_id) = &entry.node_id {
                if !index.nodes.contains_key(node_id) {
                    out.insert(("conversion", entry.key.clone(), node_id.clone()));
                }
            }
        }
    }
    out
}

/// Structural checks on the merged flat form: every list entry exists and
/// points back at its list, every parent exists, no reference is newly
/// dangling.
pub(crate) fn check_merged(
    merged: &SideIndex,
    allowed_dangling: &HashSet<DanglingRef>,
) -> Result<(), MergeAbort> {
    let mut listed = 0usize;
    for (parent, ids) in &merged.lists {
        match parent {
            ParentKey::Root => {}
            ParentKey::Page(page) => {
                if !merged.pages.iter().any(|candidate| &candidate.id == page) {
                    return Err(invalid(format!(
                        "children listed under missing page {page}"
                    )));
                }
            }
            ParentKey::Node(node) => {
                if !merged.nodes.contains_key(node) {
                    return Err(invalid(format!(
                        "children listed under missing node {node}"
                    )));
                }
            }
        }
        for id in ids {
            let Some(slot) = merged.nodes.get(id) else {
                return Err(invalid(format!("child list names missing node {id}")));
            };
            if &slot.parent != parent {
                return Err(invalid(format!(
                    "node {id} is listed under the wrong parent"
                )));
            }
            listed += 1;
        }
    }
    if listed != merged.nodes.len() {
        return Err(invalid(format!(
            "{} nodes are not in any child list",
            merged.nodes.len() - listed
        )));
    }
    if let Some(new) = dangling_refs(merged)
        .into_iter()
        .find(|reference| !allowed_dangling.contains(reference))
    {
        return Err(invalid(format!(
            "new dangling {} reference from {} to {}",
            new.0, new.1, new.2
        )));
    }
    Ok(())
}

/// The assembled document must serialize and parse back to itself.
pub(crate) fn check_round_trip(doc: &PenDocument) -> Result<(), MergeAbort> {
    let bytes = serde_json::to_vec(doc)
        .map_err(|error| invalid(format!("the result does not serialize: {error}")))?;
    let parsed: PenDocument = serde_json::from_slice(&bytes)
        .map_err(|error| invalid(format!("the result does not parse back: {error}")))?;
    if &parsed != doc {
        return Err(invalid(
            "the result changes when saved and loaded again".to_owned(),
        ));
    }
    Ok(())
}

fn invalid(reason: String) -> MergeAbort {
    MergeAbort::InvalidResult(reason)
}
