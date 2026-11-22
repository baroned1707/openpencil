//! Merge the order of one container's children (or of the pages).

use std::collections::{HashMap, HashSet};

/// The merged order plus what happened.
pub(crate) struct OrderOutcome {
    pub order: Vec<String>,
    /// THEIRS reordered and MINE did not: THEIRS' order was taken.
    pub adopted_theirs: bool,
    /// Both reordered differently: MINE's order was taken.
    pub conflict: bool,
}

/// Order `members` using the three sibling lists.
///
/// Each list is first restricted to `members`. The primary order is MINE's,
/// except when only THEIRS reordered. Members the primary lacks (added by the
/// other side, or moved in) are placed right after their previous sibling in
/// the other list, or first when they had none. Members in neither list (never
/// expected) are appended in id order so the result stays deterministic.
pub(crate) fn merge_order(
    members: &HashSet<&str>,
    base: &[String],
    mine: &[String],
    theirs: &[String],
) -> OrderOutcome {
    let base_c = restrict(base, members);
    let mine_c = restrict(mine, members);
    let theirs_c = restrict(theirs, members);
    let mine_reordered = reordered(&base_c, &mine_c);
    let theirs_reordered = reordered(&base_c, &theirs_c);
    let adopted_theirs = theirs_reordered && !mine_reordered;
    let conflict = mine_reordered && theirs_reordered && reordered(&mine_c, &theirs_c);
    let (primary, secondary) = if adopted_theirs {
        (&theirs_c, &mine_c)
    } else {
        (&mine_c, &theirs_c)
    };

    let primary_set: HashSet<&str> = primary.iter().copied().collect();
    let mut front: Vec<&str> = Vec::new();
    let mut after: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut anchor: Option<&str> = None;
    for &id in secondary {
        if primary_set.contains(id) {
            anchor = Some(id);
        } else if let Some(prev) = anchor {
            after.entry(prev).or_default().push(id);
        } else {
            front.push(id);
        }
    }
    let mut order: Vec<String> = Vec::with_capacity(members.len());
    let mut placed: HashSet<&str> = HashSet::with_capacity(members.len());
    for id in front {
        if placed.insert(id) {
            order.push(id.to_owned());
        }
    }
    for &id in primary {
        if placed.insert(id) {
            order.push(id.to_owned());
        }
        if let Some(extra) = after.remove(id) {
            for id in extra {
                if placed.insert(id) {
                    order.push(id.to_owned());
                }
            }
        }
    }
    let mut missing: Vec<&str> = members
        .iter()
        .copied()
        .filter(|id| !placed.contains(id))
        .collect();
    missing.sort_unstable();
    order.extend(missing.into_iter().map(str::to_owned));
    OrderOutcome {
        order,
        adopted_theirs,
        conflict,
    }
}

fn restrict<'a>(list: &'a [String], members: &HashSet<&str>) -> Vec<&'a str> {
    list.iter()
        .map(String::as_str)
        .filter(|id| members.contains(id))
        .collect()
}

/// Whether the relative order of the elements both lists share differs.
fn reordered(a: &[&str], b: &[&str]) -> bool {
    if a == b {
        return false;
    }
    let a_set: HashSet<&str> = a.iter().copied().collect();
    let b_set: HashSet<&str> = b.iter().copied().collect();
    !a.iter()
        .filter(|id| b_set.contains(**id))
        .eq(b.iter().filter(|id| a_set.contains(**id)))
}
