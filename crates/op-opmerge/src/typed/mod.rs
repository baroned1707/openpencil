//! Typed three-way merge of two edited [`PenDocument`]s.
//!
//! [`merge`] combines MINE (the live, possibly unsaved document) and THEIRS
//! (the file as someone else changed it on disk) against BASE (the document as
//! both started from). Unlike the JSON merge in the crate root it works on the
//! parsed schema types, moves nodes instead of cloning them and keys everything
//! by id in hash maps, so a document of tens of thousands of nodes merges in
//! linear time.
//!
//! # Rules
//!
//! | Case | Result |
//! |---|---|
//! | node only in THEIRS | adopted after its previous sibling in THEIRS |
//! | node only in MINE | kept |
//! | both added the same id, different content or parent | MINE's node gets a fresh id and every MINE reference follows (`collision_remap`) |
//! | changed on one side only (properties, parent, order) | that change |
//! | changed differently on both sides | MINE, per property; counted in `kept_mine_on_conflict` |
//! | deleted on one side, modified on the other | kept, with its ancestors and a referenced master; counted |
//! | pages, variables, themes | three-way by key; deletes and adds applied, delete-vs-modify keeps, both changed: MINE |
//! | other top-level fields | three-way per field, MINE on a clash |
//!
//! # Safety
//!
//! Every result is checked before it is returned: ids are unique, every node
//! hangs under an existing parent without a cycle, no reference is newly
//! dangling, and the document survives a serialize/parse round trip. Anything
//! doubtful returns [`MergeAbort`]; the caller keeps its document unchanged.
//! The inputs are taken by value because the merge moves nodes out of them:
//! pass snapshots, so an abort leaves the live document untouched.
//!
//! # Not covered
//!
//! - Selection and instance-virtual ids (`ref__child`) are not in the document;
//!   a caller that holds them must remap with [`MergeReport::remapped_ids`].
//! - Images are inline `Arc<str>` values in the typed document, so there is no
//!   image table to merge here (that is a JSON-level concern).
//! - Pages are keyed, never remapped: a page both sides added under one id is
//!   merged as one page.
//! - Untyped JSON (`events`, `bindings`, ...) is never rewritten; a remap that
//!   would leave a stale id in it aborts.

mod child_order;
mod collision_remap;
mod doc_fields;
mod node_access;
mod node_fate;
mod node_merge;
mod pages;
mod report;
mod sides;
mod three_way;
mod tree_index;
mod validate;

#[cfg(test)]
mod test_support;
#[cfg(test)]
mod tests_basic;
#[cfg(test)]
mod tests_conflicts;
#[cfg(test)]
mod tests_scale;
#[cfg(test)]
mod tests_structure;

use std::collections::{HashMap, HashSet};

use jian_ops_schema::node::PenNode;
use jian_ops_schema::PenDocument;

pub use report::{MergeAbort, MergeOutcome, MergeReport};

use child_order::merge_order;
use node_merge::{merge_shells, merged_parent};
use sides::Sides;
use three_way::Pick;
use tree_index::{NodeSlot, ParentKey, SideIndex};
use validate::{check_merged, check_round_trip, dangling_refs};

/// Merge `mine` and `theirs`, both derived from `base`.
///
/// Returns the merged document and a report, or a [`MergeAbort`] when any
/// input or result looks wrong.
pub fn merge(
    base: PenDocument,
    mine: PenDocument,
    theirs: PenDocument,
) -> Result<MergeOutcome, MergeAbort> {
    let mut report = MergeReport::default();
    let base = SideIndex::flatten(base, "base")?;
    let mut mine = SideIndex::flatten(mine, "mine")?;
    let theirs = SideIndex::flatten(theirs, "theirs")?;

    report.remapped_ids = collision_remap::resolve_collisions(&base, &mut mine, &theirs)?;

    let mut allowed = dangling_refs(&base);
    allowed.extend(dangling_refs(&mine));
    allowed.extend(dangling_refs(&theirs));

    let mut sides = Sides { base, mine, theirs };
    let mut alive_pages = pages::initial_alive(&sides, &mut report);
    let fates = node_fate::compute(&sides, &mut alive_pages, &mut report)?;
    let lists = merge_child_lists(&sides, &fates.parents, &mut report)?;

    // Empty pages field: keep the representation of the side it agrees with.
    let pages_present_if_empty = if sides.mine.pages.is_empty() {
        sides.mine.pages_present
    } else if sides.theirs.pages.is_empty() {
        sides.theirs.pages_present
    } else {
        false
    };
    let merged_pages = pages::merge_pages(&mut sides, &alive_pages, &mut report);
    let nodes = merge_nodes(&mut sides, &fates.parents, &mut report)?;

    let Sides { base, mine, theirs } = sides;
    let mut doc = doc_fields::merge_doc_fields(base.doc, mine.doc, theirs.doc, &mut report);
    doc.pages = None;
    let merged = SideIndex {
        doc,
        pages_present: !merged_pages.is_empty() || pages_present_if_empty,
        pages: merged_pages,
        nodes,
        lists,
    };
    check_merged(&merged, &allowed)?;
    let document = merged.assemble()?;
    check_round_trip(&document)?;
    Ok(MergeOutcome {
        merged: document,
        report,
    })
}

/// Order the children of every container that has survivors.
fn merge_child_lists(
    sides: &Sides,
    parents: &HashMap<String, ParentKey>,
    report: &mut MergeReport,
) -> Result<HashMap<ParentKey, Vec<String>>, MergeAbort> {
    let mut members: HashMap<&ParentKey, HashSet<&str>> = HashMap::new();
    for (id, parent) in parents {
        members.entry(parent).or_default().insert(id.as_str());
    }
    let none: Vec<String> = Vec::new();
    let mut lists = HashMap::with_capacity(members.len());
    for (parent, set) in members {
        let base = sides.base.lists.get(parent).unwrap_or(&none);
        let mine = sides.mine.lists.get(parent).unwrap_or(&none);
        let theirs = sides.theirs.lists.get(parent).unwrap_or(&none);
        if let ParentKey::Node(tabs_id) = parent {
            reject_tabs_edited_on_both_sides(sides, tabs_id, base, mine, theirs)?;
        }
        let outcome = merge_order(&set, base, mine, theirs);
        if outcome.adopted_theirs {
            report.updated_from_theirs += 1;
        }
        if outcome.conflict {
            report.kept_mine_on_conflict += 1;
        }
        lists.insert(parent.clone(), outcome.order);
    }
    Ok(lists)
}

/// A tabs node's panels are parallel to its tab list, so two independent edits
/// of its children cannot be combined safely.
fn reject_tabs_edited_on_both_sides(
    sides: &Sides,
    id: &str,
    base: &[String],
    mine: &[String],
    theirs: &[String],
) -> Result<(), MergeAbort> {
    let (_, mine_slot, theirs_slot) = sides.slots(id);
    let is_tabs = [mine_slot, theirs_slot]
        .into_iter()
        .flatten()
        .any(|slot| matches!(*slot.shell, PenNode::Tabs(_)));
    if is_tabs && mine != base && theirs != base && mine != theirs {
        return Err(MergeAbort::TabsChangedOnBothSides(id.to_owned()));
    }
    Ok(())
}

/// Pick or merge the shell of every surviving node, moving it out of MINE or
/// THEIRS.
fn merge_nodes(
    sides: &mut Sides,
    parents: &HashMap<String, ParentKey>,
    report: &mut MergeReport,
) -> Result<HashMap<String, NodeSlot>, MergeAbort> {
    let mut out = HashMap::with_capacity(parents.len());
    for (id, parent) in parents {
        let base = sides.base.nodes.get(id);
        let mine = sides.mine.nodes.remove(id);
        let theirs = sides.theirs.nodes.remove(id);
        let (shell, had_children) = match (mine, theirs) {
            (Some(mine), Some(theirs)) => {
                let parent_pick = merged_parent(base, Some(&mine), Some(&theirs))
                    .map_or(Pick::Same, |(_, pick)| pick);
                let outcome = match base {
                    Some(base) => merge_shells(base, mine, theirs),
                    None if mine.same_content(&theirs) => node_merge::ShellOutcome {
                        shell: mine.shell,
                        had_children: mine.had_children,
                        took_theirs: false,
                        conflicts: 0,
                    },
                    None => {
                        return Err(MergeAbort::InvalidResult(format!(
                            "node {id} was added on both sides with different content"
                        )))
                    }
                };
                report.kept_mine_on_conflict += outcome.conflicts;
                if parent_pick == Pick::Conflict {
                    report.kept_mine_on_conflict += 1;
                }
                if outcome.took_theirs || parent_pick == Pick::Theirs {
                    report.updated_from_theirs += 1;
                }
                (outcome.shell, outcome.had_children)
            }
            (Some(mine), None) => (mine.shell, mine.had_children),
            (None, Some(theirs)) => {
                if base.is_none() {
                    report.added_from_theirs += 1;
                }
                (theirs.shell, theirs.had_children)
            }
            (None, None) => continue,
        };
        out.insert(
            id.clone(),
            NodeSlot {
                shell,
                had_children,
                parent: parent.clone(),
            },
        );
    }
    Ok(out)
}
