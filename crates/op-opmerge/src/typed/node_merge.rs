//! Merge one node present in the merged document: where it sits and what it
//! looks like.

use jian_ops_schema::node::PenNode;
use serde_json::{Map, Value};

use super::three_way::{pick3, Pick};
use super::tree_index::{NodeSlot, ParentKey};

/// The parent a node gets in the merged tree, and how it was chosen.
///
/// A node on one side only takes that side's parent. A node on both sides
/// takes a one-sided move, and MINE's parent when both moved it differently.
pub(crate) fn merged_parent(
    base: Option<&NodeSlot>,
    mine: Option<&NodeSlot>,
    theirs: Option<&NodeSlot>,
) -> Option<(ParentKey, Pick)> {
    match (mine, theirs) {
        (Some(m), Some(t)) => {
            let pick = pick3(base.map(|b| &b.parent), &m.parent, &t.parent);
            let parent = if pick == Pick::Theirs {
                &t.parent
            } else {
                &m.parent
            };
            Some((parent.clone(), pick))
        }
        (Some(m), None) => Some((m.parent.clone(), Pick::Mine)),
        (None, Some(t)) => Some((t.parent.clone(), Pick::Theirs)),
        (None, None) => None,
    }
}

/// A merged shell and what it cost.
pub(crate) struct ShellOutcome {
    pub shell: Box<PenNode>,
    pub had_children: bool,
    /// THEIRS contributed at least one change.
    pub took_theirs: bool,
    /// Properties both sides changed differently (MINE kept).
    pub conflicts: usize,
}

/// Merge the shells of a node that all three documents have.
///
/// Whole-node three-way first; only when both sides changed the node is it
/// merged per property, so MINE's move does not discard THEIRS' new fill.
pub(crate) fn merge_shells(base: &NodeSlot, mine: NodeSlot, theirs: NodeSlot) -> ShellOutcome {
    if mine.same_content(&theirs) {
        return keep_mine(mine, false, 0);
    }
    if mine.same_content(base) {
        return ShellOutcome {
            shell: theirs.shell,
            had_children: theirs.had_children,
            took_theirs: true,
            conflicts: 0,
        };
    }
    if theirs.same_content(base) {
        return keep_mine(mine, false, 0);
    }
    merge_by_property(base, mine, &theirs)
}

fn keep_mine(mine: NodeSlot, took_theirs: bool, conflicts: usize) -> ShellOutcome {
    ShellOutcome {
        shell: mine.shell,
        had_children: mine.had_children,
        took_theirs,
        conflicts,
    }
}

/// Per-key three-way merge over the serialized shells. Any failure falls back
/// to MINE's whole shell, counted as one conflict.
fn merge_by_property(base: &NodeSlot, mine: NodeSlot, theirs: &NodeSlot) -> ShellOutcome {
    let (Some(base_map), Some(mine_map), Some(theirs_map)) = (
        shell_object(&base.shell),
        shell_object(&mine.shell),
        shell_object(&theirs.shell),
    ) else {
        return keep_mine(mine, false, 1);
    };
    let mut merged = Map::new();
    let mut conflicts = 0usize;
    let mut took_theirs = false;
    let keys: std::collections::BTreeSet<&String> = base_map
        .keys()
        .chain(mine_map.keys())
        .chain(theirs_map.keys())
        .collect();
    for key in keys {
        let (b, m, t) = (base_map.get(key), mine_map.get(key), theirs_map.get(key));
        let chosen = match pick3(Some(&b), &m, &t) {
            Pick::Same | Pick::Mine => m,
            Pick::Theirs => {
                took_theirs = true;
                t
            }
            Pick::Conflict => {
                conflicts += 1;
                m
            }
        };
        if let Some(value) = chosen {
            merged.insert(key.clone(), value.clone());
        }
    }
    let children_pick = pick3(
        Some(&base.had_children),
        &mine.had_children,
        &theirs.had_children,
    );
    let had_children = match children_pick {
        Pick::Theirs => {
            took_theirs = true;
            theirs.had_children
        }
        Pick::Conflict => {
            conflicts += 1;
            mine.had_children
        }
        Pick::Same | Pick::Mine => mine.had_children,
    };
    match serde_json::from_value::<PenNode>(Value::Object(merged)) {
        Ok(shell) if super::node_access::id(&shell) == super::node_access::id(&mine.shell) => {
            ShellOutcome {
                shell: Box::new(shell),
                had_children,
                took_theirs,
                conflicts,
            }
        }
        _ => keep_mine(mine, false, conflicts.max(1)),
    }
}

fn shell_object(shell: &PenNode) -> Option<Map<String, Value>> {
    match serde_json::to_value(shell).ok()? {
        Value::Object(map) => Some(map),
        _ => None,
    }
}
