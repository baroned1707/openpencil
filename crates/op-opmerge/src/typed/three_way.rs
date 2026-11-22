//! The two three-way primitives every other step builds on: pick one value of
//! three, and merge two keyed maps.

use std::collections::{BTreeMap, BTreeSet};

use super::report::MergeReport;

/// Which side a three-way pick took.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Pick {
    /// MINE and THEIRS agree (or both changed to the same value).
    Same,
    /// Only MINE changed; MINE taken.
    Mine,
    /// Only THEIRS changed; THEIRS taken.
    Theirs,
    /// Both changed differently; MINE taken and counted as a conflict.
    Conflict,
}

/// Three-way decision on one value. `base` is `None` when BASE has no such
/// value (then two different values are a conflict).
pub(crate) fn pick3<T: PartialEq + ?Sized>(base: Option<&T>, mine: &T, theirs: &T) -> Pick {
    if mine == theirs {
        Pick::Same
    } else if base == Some(mine) {
        Pick::Theirs
    } else if base == Some(theirs) {
        Pick::Mine
    } else {
        Pick::Conflict
    }
}

/// Three-way pick of one owned value; counts the outcome in `report`.
pub(crate) fn pick_value<T: PartialEq>(
    base: Option<&T>,
    mine: T,
    theirs: T,
    report: &mut MergeReport,
) -> T {
    match pick3(base, &mine, &theirs) {
        Pick::Same => theirs,
        Pick::Mine => mine,
        Pick::Theirs => {
            report.updated_from_theirs += 1;
            theirs
        }
        Pick::Conflict => {
            report.kept_mine_on_conflict += 1;
            mine
        }
    }
}

/// Union-by-key merge of three maps (variables, themes).
///
/// - present on both sides: three-way on the value;
/// - added on one side: kept;
/// - deleted on one side and unchanged on the other: deleted;
/// - deleted on one side and modified on the other: kept and counted.
pub(crate) fn merge_keyed<V: PartialEq>(
    base: BTreeMap<String, V>,
    mut mine: BTreeMap<String, V>,
    mut theirs: BTreeMap<String, V>,
    report: &mut MergeReport,
) -> BTreeMap<String, V> {
    let keys: BTreeSet<String> = base
        .keys()
        .chain(mine.keys())
        .chain(theirs.keys())
        .cloned()
        .collect();
    let mut out = BTreeMap::new();
    for key in keys {
        let base_value = base.get(&key);
        let kept = match (mine.remove(&key), theirs.remove(&key)) {
            (Some(m), Some(t)) => Some(match pick3(base_value, &m, &t) {
                Pick::Same | Pick::Mine => m,
                Pick::Theirs => {
                    report.updated_from_theirs += 1;
                    t
                }
                Pick::Conflict => {
                    report.kept_mine_on_conflict += 1;
                    m
                }
            }),
            (Some(m), None) => match base_value {
                None => Some(m),
                Some(b) if *b == m => {
                    report.deleted_from_theirs += 1;
                    None
                }
                Some(_) => {
                    report.deleted_vs_modified_kept += 1;
                    Some(m)
                }
            },
            (None, Some(t)) => match base_value {
                None => {
                    report.added_from_theirs += 1;
                    Some(t)
                }
                Some(b) if *b == t => None,
                Some(_) => {
                    report.deleted_vs_modified_kept += 1;
                    Some(t)
                }
            },
            (None, None) => None,
        };
        if let Some(value) = kept {
            out.insert(key, value);
        }
    }
    out
}

/// Merge an optional map field. When the result is empty the field keeps the
/// representation (absent or present-but-empty) of the side it agrees with,
/// so `merge(base, mine, base)` equals `mine` exactly.
pub(crate) fn merge_optional_map<V: PartialEq>(
    base: Option<BTreeMap<String, V>>,
    mine: Option<BTreeMap<String, V>>,
    theirs: Option<BTreeMap<String, V>>,
    report: &mut MergeReport,
) -> Option<BTreeMap<String, V>> {
    let mine_empty = mine.as_ref().is_none_or(BTreeMap::is_empty);
    let mine_absent = mine.is_none();
    let theirs_empty = theirs.as_ref().is_none_or(BTreeMap::is_empty);
    let theirs_absent = theirs.is_none();
    let merged = merge_keyed(
        base.unwrap_or_default(),
        mine.unwrap_or_default(),
        theirs.unwrap_or_default(),
        report,
    );
    if !merged.is_empty() {
        return Some(merged);
    }
    if mine_empty {
        (!mine_absent).then_some(merged)
    } else if theirs_empty {
        (!theirs_absent).then_some(merged)
    } else {
        None
    }
}
