//! The three flattened inputs, held together.

use super::tree_index::{NodeSlot, SideIndex};

/// BASE (read only), MINE and THEIRS (consumed as the merge moves nodes out).
pub(crate) struct Sides {
    pub base: SideIndex,
    pub mine: SideIndex,
    pub theirs: SideIndex,
}

impl Sides {
    /// The node `id` on each side.
    pub fn slots(&self, id: &str) -> (Option<&NodeSlot>, Option<&NodeSlot>, Option<&NodeSlot>) {
        (
            self.base.nodes.get(id),
            self.mine.nodes.get(id),
            self.theirs.nodes.get(id),
        )
    }

    /// The stored key for `id` from whichever side has it.
    pub fn known_id(&self, id: &str) -> Option<&str> {
        self.mine
            .nodes
            .get_key_value(id)
            .or_else(|| self.theirs.nodes.get_key_value(id))
            .or_else(|| self.base.nodes.get_key_value(id))
            .map(|(key, _)| key.as_str())
    }
}
