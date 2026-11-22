//! Decide which nodes survive the merge, and under which parent.
//!
//! New nodes and nodes all three sides have survive. A node one side deleted
//! survives only when the other side modified it (its properties or its
//! parent). A survivor drags its ancestors along (and a `ref` its master), so
//! the merged tree never has a node under a missing parent: those ancestors are
//! "resurrected" and counted. Untouched siblings stay deleted.

use std::collections::{HashMap, HashSet};

use super::node_access;
use super::node_merge::merged_parent;
use super::report::{MergeAbort, MergeReport};
use super::sides::Sides;
use super::tree_index::{NodeSlot, ParentKey};

/// The surviving nodes and their merged parents.
pub(crate) struct Fates {
    pub parents: HashMap<String, ParentKey>,
}

/// Compute the survivors. `alive_pages` holds the pages already alive; pages
/// holding a survivor are added to it.
pub(crate) fn compute(
    sides: &Sides,
    alive_pages: &mut HashSet<String>,
    report: &mut MergeReport,
) -> Result<Fates, MergeAbort> {
    let mut alive: HashSet<&str> = HashSet::new();
    let mut queue: Vec<&str> = Vec::new();
    let mut seen: HashSet<&str> = HashSet::new();
    let all_ids = sides
        .base
        .nodes
        .keys()
        .chain(sides.mine.nodes.keys())
        .chain(sides.theirs.nodes.keys());
    for id in all_ids {
        let id = id.as_str();
        if !seen.insert(id) {
            continue;
        }
        let (base, mine, theirs) = sides.slots(id);
        let survives = match (base, mine, theirs) {
            (None, _, _) | (Some(_), Some(_), Some(_)) => true,
            (Some(_), None, None) => false,
            (Some(b), Some(retained), None) | (Some(b), None, Some(retained)) => {
                touched(retained, b)
            }
        };
        if survives {
            alive.insert(id);
            queue.push(id);
            if base.is_some() && (mine.is_none() || theirs.is_none()) {
                report.deleted_vs_modified_kept += 1;
            }
        }
    }

    let mut parents: HashMap<String, ParentKey> = HashMap::with_capacity(alive.len());
    while let Some(id) = queue.pop() {
        let (base, mine, theirs) = sides.slots(id);
        let Some((parent, _)) = merged_parent(base, mine, theirs) else {
            continue;
        };
        match &parent {
            ParentKey::Root => {}
            ParentKey::Page(page) => {
                if alive_pages.insert(page.clone()) {
                    report.deleted_vs_modified_kept += 1;
                }
            }
            ParentKey::Node(parent_id) => {
                let known = sides
                    .known_id(parent_id)
                    .ok_or_else(|| MergeAbort::InvalidInput {
                        side: "merged",
                        reason: format!("node {id} sits under missing node {parent_id}"),
                    })?;
                if alive.insert(known) {
                    report.deleted_vs_modified_kept += 1;
                    queue.push(known);
                }
            }
        }
        for slot in [mine, theirs].into_iter().flatten() {
            if let Some(instance) = node_access::ref_node(&slot.shell) {
                if let Some(master) = sides.known_id(&instance.target) {
                    if alive.insert(master) {
                        report.deleted_vs_modified_kept += 1;
                        queue.push(master);
                    }
                }
            }
        }
        parents.insert(id.to_owned(), parent);
    }

    for id in sides.mine.nodes.keys() {
        let deleted_by_theirs =
            sides.base.nodes.contains_key(id) && !sides.theirs.nodes.contains_key(id);
        if deleted_by_theirs && !alive.contains(id.as_str()) {
            report.deleted_from_theirs += 1;
        }
    }
    Ok(Fates { parents })
}

/// The retaining side changed the node's properties or moved it.
fn touched(retained: &NodeSlot, base: &NodeSlot) -> bool {
    !retained.same_content(base) || retained.parent != base.parent
}
