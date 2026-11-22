//! Resolve ids that both sides created independently.
//!
//! Two editors that each allocate `n123` for a NEW node produce one id with
//! two meanings. The merge keeps THEIRS' meaning and gives MINE's node a fresh
//! id, rewriting every reference MINE holds to it (the field list is in the
//! `node_access` module docs). This runs as a pre-pass over MINE only, before
//! any merging, so the rest of the merge never sees a colliding id.

use std::collections::{HashMap, HashSet};

use jian_ops_schema::node::PenNode;
use serde_json::Value;

use super::node_access;
use super::report::MergeAbort;
use super::tree_index::{NodeSlot, ParentKey, SideIndex};

/// Untyped JSON fields of a node that may mention another node by id. The
/// merge cannot rewrite them, so a hit aborts. (`descendants` values are
/// checked separately.)
const UNTYPED_KEYS: [&str; 8] = [
    "events",
    "bindings",
    "lifecycle",
    "gestures",
    "semantics",
    "state",
    "animations",
    "transition",
];

/// Find MINE ids that collide with a different THEIRS node, give them fresh
/// ids and rewrite MINE. Returns `(old, new)` pairs (empty when nothing
/// collided).
pub(crate) fn resolve_collisions(
    base: &SideIndex,
    mine: &mut SideIndex,
    theirs: &SideIndex,
) -> Result<Vec<(String, String)>, MergeAbort> {
    let colliding = find_colliding(base, mine, theirs);
    if colliding.is_empty() {
        return Ok(Vec::new());
    }
    let mut taken: HashSet<&str> = HashSet::new();
    taken.extend(base.nodes.keys().map(String::as_str));
    taken.extend(mine.nodes.keys().map(String::as_str));
    taken.extend(theirs.nodes.keys().map(String::as_str));
    let mut renames: Vec<(String, String)> = Vec::with_capacity(colliding.len());
    let mut fresh: HashSet<String> = HashSet::new();
    for old in &colliding {
        // `__` is the virtual-id separator of instances, so a fresh id never
        // contains it unless the old id already did.
        let mut counter = 1usize;
        let new = loop {
            let candidate = format!("{old}-m{counter}");
            if !taken.contains(candidate.as_str()) && !fresh.contains(&candidate) {
                break candidate;
            }
            counter += 1;
        };
        fresh.insert(new.clone());
        renames.push((old.clone(), new));
    }
    let map: HashMap<String, String> = renames.iter().cloned().collect();
    reject_untyped_mentions(mine, &map)?;
    apply_renames(mine, &map);
    Ok(renames)
}

/// MINE-only walk in document order: a node absent from BASE whose id THEIRS
/// also uses collides unless it is the same node (same content, same parent).
/// Parents are visited first, so a renamed parent makes its children's
/// parents differ and they collide too.
fn find_colliding(base: &SideIndex, mine: &SideIndex, theirs: &SideIndex) -> Vec<String> {
    let mut colliding_set: HashSet<&str> = HashSet::new();
    let mut colliding: Vec<String> = Vec::new();
    let mut roots = vec![ParentKey::Root];
    roots.extend(mine.pages.iter().map(|p| ParentKey::Page(p.id.clone())));
    let mut stack: Vec<&str> = Vec::new();
    for root in &roots {
        if let Some(list) = mine.lists.get(root) {
            stack.extend(list.iter().rev().map(String::as_str));
        }
        while let Some(id) = stack.pop() {
            let Some(slot) = mine.nodes.get(id) else {
                continue;
            };
            if !base.nodes.contains_key(id) {
                if let Some(other) = theirs.nodes.get(id) {
                    let parent_renamed = matches!(
                        &slot.parent,
                        ParentKey::Node(parent) if colliding_set.contains(parent.as_str())
                    );
                    if parent_renamed || !same_node(slot, other) {
                        colliding_set.insert(id);
                        colliding.push(id.to_owned());
                    }
                }
            }
            if let Some(children) = mine.lists.get(&ParentKey::Node(id.to_owned())) {
                stack.extend(children.iter().rev().map(String::as_str));
            }
        }
    }
    colliding
}

fn same_node(a: &NodeSlot, b: &NodeSlot) -> bool {
    a.parent == b.parent && a.same_content(b)
}

/// Rewrite MINE in place: node keys and ids, parents, child lists, typed
/// reference fields and the conversion ledger.
fn apply_renames(mine: &mut SideIndex, map: &HashMap<String, String>) {
    let old_nodes = std::mem::take(&mut mine.nodes);
    mine.nodes = HashMap::with_capacity(old_nodes.len());
    for (id, mut slot) in old_nodes {
        let key = match map.get(&id) {
            Some(new) => {
                node_access::base_mut(&mut slot.shell).id = new.clone();
                new.clone()
            }
            None => id,
        };
        if let ParentKey::Node(parent) = &mut slot.parent {
            if let Some(new) = map.get(parent) {
                *parent = new.clone();
            }
        }
        rewrite_references(&mut slot.shell, map);
        mine.nodes.insert(key, slot);
    }
    let old_lists = std::mem::take(&mut mine.lists);
    mine.lists = HashMap::with_capacity(old_lists.len());
    for (key, mut ids) in old_lists {
        let key = match key {
            ParentKey::Node(id) => ParentKey::Node(map.get(&id).cloned().unwrap_or(id)),
            other => other,
        };
        for id in &mut ids {
            if let Some(new) = map.get(id.as_str()) {
                *id = new.clone();
            }
        }
        mine.lists.insert(key, ids);
    }
    if let Some(conversion) = mine.doc.conversion.as_mut() {
        for entry in &mut conversion.entries {
            if let Some(node_id) = entry.node_id.as_mut() {
                rename_in_place(node_id, map);
            }
            if let Some(node_ids) = entry.node_ids.as_mut() {
                for value in node_ids.values_mut() {
                    rename_in_place(value, map);
                }
            }
        }
    }
}

fn rename_in_place(id: &mut String, map: &HashMap<String, String>) {
    if let Some(new) = map.get(id.as_str()) {
        *id = new.clone();
    }
}

/// `descendants` keys may be `a__b__c` paths of instance-virtual ids, so each
/// `__` segment is renamed on its own.
fn rename_path(key: &str, map: &HashMap<String, String>) -> String {
    key.split("__")
        .map(|segment| map.get(segment).map_or(segment, String::as_str))
        .collect::<Vec<_>>()
        .join("__")
}

fn rewrite_references(shell: &mut PenNode, map: &HashMap<String, String>) {
    if let PenNode::Ref(instance) = shell {
        rename_in_place(&mut instance.target, map);
        if let Some(overrides) = instance.descendants.take() {
            instance.descendants = Some(
                overrides
                    .into_iter()
                    .map(|(key, value)| (rename_path(&key, map), value))
                    .collect(),
            );
        }
    }
    if let Some(container) = node_access::container_mut(shell) {
        if let Some(sticky) = container.sticky_children.as_mut() {
            for id in sticky {
                rename_in_place(id, map);
            }
        }
    }
    if let PenNode::Frame(frame) = shell {
        if let Some(slot) = frame.slot.as_mut() {
            for id in slot {
                rename_in_place(id, map);
            }
        }
    }
}

/// Abort when untyped JSON on any MINE node mentions a renamed id: the merge
/// would leave that reference pointing at THEIRS' node.
fn reject_untyped_mentions(
    mine: &SideIndex,
    map: &HashMap<String, String>,
) -> Result<(), MergeAbort> {
    let ids: Vec<&str> = map.keys().map(String::as_str).collect();
    for (holder, slot) in &mine.nodes {
        let Ok(Value::Object(fields)) = serde_json::to_value(&slot.shell) else {
            return Err(MergeAbort::InvalidResult(format!(
                "node {holder} could not be inspected for references"
            )));
        };
        for key in UNTYPED_KEYS {
            if let Some(value) = fields.get(key) {
                if let Some(id) = mentions(value, &ids) {
                    return Err(MergeAbort::UntypedReference {
                        id: id.to_owned(),
                        holder: holder.clone(),
                    });
                }
            }
        }
        if let Some(Value::Object(overrides)) = fields.get("descendants") {
            for value in overrides.values() {
                if let Some(id) = mentions(value, &ids) {
                    return Err(MergeAbort::UntypedReference {
                        id: id.to_owned(),
                        holder: holder.clone(),
                    });
                }
            }
        }
    }
    Ok(())
}

/// The first id in `ids` that occurs as a whole token in any string of `value`.
fn mentions<'a>(value: &Value, ids: &[&'a str]) -> Option<&'a str> {
    match value {
        Value::String(text) => ids.iter().copied().find(|id| contains_token(text, id)),
        Value::Array(items) => items.iter().find_map(|item| mentions(item, ids)),
        Value::Object(fields) => fields.values().find_map(|item| mentions(item, ids)),
        _ => None,
    }
}

fn is_id_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_' || ch == '-'
}

fn contains_token(text: &str, token: &str) -> bool {
    if token.is_empty() {
        return false;
    }
    text.match_indices(token).any(|(start, _)| {
        let before = text[..start].chars().next_back();
        let after = text[start + token.len()..].chars().next();
        !before.is_some_and(is_id_char) && !after.is_some_and(is_id_char)
    })
}
