//! Run the write-time scans one stage at a time under the request's budget.
//!
//! A stage is one scan (layout, contrast, icons, ...). Before a stage starts
//! the ambient [`op_orchestrator::work_budget`] is checked; a stage that finds
//! the budget spent is skipped, and one the budget ran out in (the scans tick
//! it as they walk the tree) is reported as incomplete. Either way the write
//! that asked for the feedback is not affected: the caller gets what the other
//! stages found plus one note per stage that did not finish.
//!
//! Without an installed budget every stage runs, exactly as before.

use jian_ops_schema::node::PenNode;
use op_editor_core::pen_node_ext::PenNodeExt;
use op_orchestrator::work_budget;

/// Collects the notes of the stages that did not finish.
pub(super) struct ScanStages<'a> {
    page: &'a [PenNode],
    skipped: Vec<String>,
}

impl<'a> ScanStages<'a> {
    pub(super) fn new(page: &'a [PenNode]) -> Self {
        Self {
            page,
            skipped: Vec::new(),
        }
    }

    /// Run `scan` as stage `name`; `T::default()` when the budget was already
    /// spent. A scan the budget ran out in keeps what it found.
    pub(super) fn run<T: Default>(&mut self, name: &str, scan: impl FnOnce() -> T) -> T {
        let Some(budget) = work_budget::current() else {
            return scan();
        };
        if !budget.check() {
            self.note(name, budget.limit());
            return T::default();
        }
        budget.set_stage(name);
        let found = scan();
        if budget.is_stopped() {
            self.note(name, budget.limit());
        }
        found
    }

    /// The `diagnosticsSkipped` lines, empty when every stage finished.
    pub(super) fn into_notes(self) -> Vec<String> {
        self.skipped
    }

    fn note(&mut self, name: &str, limit: std::time::Duration) {
        let nodes = count_nodes(self.page);
        self.skipped.push(format!(
            "{name}: page has {} nodes, budget {} s exceeded; run lint_document",
            with_thousands(nodes),
            seconds(limit),
        ));
    }
}

fn count_nodes(nodes: &[PenNode]) -> usize {
    nodes
        .iter()
        .map(|node| 1 + node.children().map_or(0, |kids| count_nodes(kids)))
        .sum()
}

/// `31012` as `31,012`.
fn with_thousands(value: usize) -> String {
    let digits = value.to_string();
    let mut out = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// `8` for 8 s, `0.5` for 500 ms.
fn seconds(limit: std::time::Duration) -> String {
    if limit.subsec_nanos() == 0 {
        limit.as_secs().to_string()
    } else {
        format!("{:.1}", limit.as_secs_f64())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thousands_and_seconds_read_naturally() {
        assert_eq!(with_thousands(31_012), "31,012");
        assert_eq!(with_thousands(999), "999");
        assert_eq!(with_thousands(1_000_000), "1,000,000");
        assert_eq!(seconds(std::time::Duration::from_secs(8)), "8");
        assert_eq!(seconds(std::time::Duration::from_millis(500)), "0.5");
    }
}
