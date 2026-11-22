//! Public result and error types of the typed merge.

use jian_ops_schema::PenDocument;

/// What the merge did, for the "merged changes from disk" notice and for tests.
///
/// Counters count items of every kind the merge handles: nodes, pages,
/// variables, themes and top-level document fields.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MergeReport {
    /// Items that exist only on THEIRS and were adopted.
    pub added_from_theirs: usize,
    /// Items (or one property group / parent / child order of an item) where
    /// only THEIRS changed relative to BASE and the change was taken.
    pub updated_from_theirs: usize,
    /// Items removed from MINE because THEIRS deleted them and MINE had not
    /// touched them.
    pub deleted_from_theirs: usize,
    /// Same-property conflicts resolved in favour of MINE (one per property,
    /// parent, child order or top-level field that both sides changed
    /// differently).
    pub kept_mine_on_conflict: usize,
    /// Items one side deleted and the other side modified; they were kept.
    /// Ancestors and referenced masters kept only to hold such an item count
    /// too.
    pub deleted_vs_modified_kept: usize,
    /// MINE nodes whose id was reused by a different THEIRS node:
    /// `(old MINE id, fresh id)`.
    pub remapped_ids: Vec<(String, String)>,
}

impl MergeReport {
    /// True when nothing from THEIRS changed MINE and no conflict arose.
    pub fn is_noop(&self) -> bool {
        self.added_from_theirs == 0
            && self.updated_from_theirs == 0
            && self.deleted_from_theirs == 0
            && self.kept_mine_on_conflict == 0
            && self.deleted_vs_modified_kept == 0
            && self.remapped_ids.is_empty()
    }
}

/// A successful merge.
#[derive(Debug)]
pub struct MergeOutcome {
    /// The merged document. Every id is unique and every reference the merge
    /// can see resolves (or already dangled in an input).
    pub merged: PenDocument,
    /// Counters describing the merge.
    pub report: MergeReport,
}

/// The merge refused to produce a result. The caller keeps its current
/// document and falls back to the "changed on disk" prompt.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum MergeAbort {
    /// An input document reuses a node or page id.
    #[error("the {side} document has a duplicate id: {id}")]
    DuplicateId {
        /// Which input (`base`, `mine` or `theirs`).
        side: &'static str,
        /// The repeated id.
        id: String,
    },
    /// An input is structurally unusable (a node under a missing parent, or
    /// children on a variant that cannot hold them).
    #[error("the {side} document is inconsistent: {reason}")]
    InvalidInput {
        /// Which input.
        side: &'static str,
        /// What is wrong.
        reason: String,
    },
    /// A remapped id appears inside untyped JSON the merge cannot rewrite.
    #[error("node id {id} is referenced from untyped data on node {holder}")]
    UntypedReference {
        /// The id that would have been remapped.
        id: String,
        /// The node holding the untyped reference.
        holder: String,
    },
    /// Both sides edited the children of one tabs node (panels are parallel to
    /// the tab list), which cannot be combined safely.
    #[error("both sides changed the children of tabs node {0}")]
    TabsChangedOnBothSides(String),
    /// The merged result failed a final check.
    #[error("the merged document is invalid: {0}")]
    InvalidResult(String),
}
