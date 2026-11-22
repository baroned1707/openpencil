//! Merge the document's pages: which pages survive, their properties and
//! their order. A page's children are ordinary nodes handled by the node steps.

use std::collections::{HashMap, HashSet};

use super::child_order::merge_order;
use super::report::MergeReport;
use super::sides::Sides;
use super::three_way::pick_value;
use super::tree_index::PageShell;

fn by_id(pages: &[PageShell]) -> HashMap<&str, &PageShell> {
    pages.iter().map(|page| (page.id.as_str(), page)).collect()
}

/// Pages that survive before any node needs them: new pages, pages all three
/// have, and pages one side deleted but the other modified (counted).
pub(crate) fn initial_alive(sides: &Sides, report: &mut MergeReport) -> HashSet<String> {
    let base = by_id(&sides.base.pages);
    let mine = by_id(&sides.mine.pages);
    let theirs = by_id(&sides.theirs.pages);
    let mut alive = HashSet::new();
    let ids = sides
        .base
        .pages
        .iter()
        .chain(&sides.mine.pages)
        .chain(&sides.theirs.pages)
        .map(|page| page.id.as_str());
    for id in ids {
        if alive.contains(id) {
            continue;
        }
        let survives = match (base.get(id), mine.get(id), theirs.get(id)) {
            (None, _, _) | (Some(_), Some(_), Some(_)) => true,
            (Some(_), None, None) => false,
            (Some(b), Some(retained), None) | (Some(b), None, Some(retained)) => {
                let kept = retained != b;
                if kept {
                    report.deleted_vs_modified_kept += 1;
                }
                kept
            }
        };
        if survives {
            alive.insert(id.to_owned());
        }
    }
    alive
}

/// Merge the surviving pages: properties three-way (MINE on a clash), order via
/// the shared sibling-order merge. Consumes MINE's and THEIRS' page shells.
pub(crate) fn merge_pages(
    sides: &mut Sides,
    alive: &HashSet<String>,
    report: &mut MergeReport,
) -> Vec<PageShell> {
    let ids =
        |pages: &[PageShell]| -> Vec<String> { pages.iter().map(|page| page.id.clone()).collect() };
    let base_ids = ids(&sides.base.pages);
    let mine_ids = ids(&sides.mine.pages);
    let theirs_ids = ids(&sides.theirs.pages);
    let members: HashSet<&str> = alive.iter().map(String::as_str).collect();
    let order = merge_order(&members, &base_ids, &mine_ids, &theirs_ids);
    if order.adopted_theirs {
        report.updated_from_theirs += 1;
    }
    if order.conflict {
        report.kept_mine_on_conflict += 1;
    }

    let mut mine: HashMap<String, PageShell> = std::mem::take(&mut sides.mine.pages)
        .into_iter()
        .map(|page| (page.id.clone(), page))
        .collect();
    let mut theirs: HashMap<String, PageShell> = std::mem::take(&mut sides.theirs.pages)
        .into_iter()
        .map(|page| (page.id.clone(), page))
        .collect();
    let base = by_id(&sides.base.pages);

    let mut out = Vec::with_capacity(order.order.len());
    for id in order.order {
        let page = match (mine.remove(&id), theirs.remove(&id)) {
            (Some(m), Some(t)) => merge_page(base.get(id.as_str()).copied(), m, t, report),
            (Some(m), None) => m,
            (None, Some(t)) => {
                if base.contains_key(id.as_str()) {
                    // Kept because THEIRS modified a page MINE deleted
                    // (already counted when the page was found alive).
                } else {
                    report.added_from_theirs += 1;
                }
                t
            }
            (None, None) => continue,
        };
        out.push(page);
    }
    out
}

fn merge_page(
    base: Option<&PageShell>,
    mine: PageShell,
    theirs: PageShell,
    report: &mut MergeReport,
) -> PageShell {
    PageShell {
        id: mine.id,
        name: pick_value(base.map(|b| &b.name), mine.name, theirs.name, report),
        background_color: pick_value(
            base.map(|b| &b.background_color),
            mine.background_color,
            theirs.background_color,
            report,
        ),
        state: pick_value(base.map(|b| &b.state), mine.state, theirs.state, report),
        lifecycle: pick_value(
            base.map(|b| &b.lifecycle),
            mine.lifecycle,
            theirs.lifecycle,
            report,
        ),
    }
}
