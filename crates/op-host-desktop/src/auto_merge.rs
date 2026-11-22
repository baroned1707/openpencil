//! Automatic merge of a changed file into an open, unsaved tab: the pure part.
//! `auto_merge_host.rs` gathers the facts and acts.
//!
//! When the external-change check finds a DIRTY tab whose file changed behind
//! the editor's back, it used to mark the tab 'changed on disk' and ask on the
//! next Save. Now, when the tab has a BASE (`disk_base_host.rs`) the editor can
//! merge the three versions instead (`op_opmerge::typed::merge`): the unsaved
//! document is MINE, the file is THEIRS, the base is what both started from.
//! MINE wins a same-property conflict; a node one side deleted and the other
//! changed is kept. Anything doubtful declines, and a decline changes nothing:
//! the tab is marked and the Save prompt asks, exactly as before.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use op_host_services::disk_fingerprint::DiskFingerprint;
use op_host_services::doc_io::premerge_backup::PremergeError;
use op_opmerge::typed::{MergeAbort, MergeReport};

/// A file written less than this long ago may still be being written (a git
/// checkout, an editor saving); the merge waits for it to settle.
pub(crate) const QUIET_PERIOD: Duration = Duration::from_millis(1_000);

/// Why a changed file was NOT merged into its tab. None of these changes the
/// document; the caller falls back to marking the tab.
#[derive(Debug, thiserror::Error)]
pub(crate) enum MergeDecline {
    #[error("auto_merge_external_changes is off")]
    SettingOff,
    #[error("the tab has no unsaved edits")]
    NotDirty,
    #[error("a collaboration session is bound to the tab")]
    CollaborationBound,
    #[error("a save of the file is in flight")]
    SaveInFlight,
    #[error("a property or name field is being edited, or a drag is in progress")]
    Busy,
    #[error("an agent run is live in the tab; the merge waits for it to end")]
    RunLive,
    #[error("no base document is known for the file")]
    NoBase,
    #[error("the file was already judged unmergeable at this state")]
    AlreadyDeclined,
    #[error("the file changed less than a second ago")]
    Settling,
    #[error("the file changed while it was being read")]
    FileMoved,
    #[error("the file cannot be loaded: {0}")]
    TheirsUnparsable(String),
    #[error("the file uses an older schema")]
    NeedsSchemaUpgrade,
    #[error("the file is empty or too large to be vouched for by a hash")]
    NoContentHash,
    #[error("the tab cannot be reached right now")]
    SlotUnavailable,
    #[error("{0}")]
    Aborted(MergeAbort),
    #[error("the backup of the unsaved version failed: {0}")]
    BackupFailed(PremergeError),
}

impl MergeDecline {
    /// Whether looking at the same file state again would end the same way, so
    /// the file is not parsed and merged a second time until it changes.
    pub(crate) fn is_final_for_this_file_state(&self) -> bool {
        matches!(
            self,
            Self::TheirsUnparsable(_)
                | Self::NeedsSchemaUpgrade
                | Self::NoContentHash
                | Self::Aborted(_)
                | Self::BackupFailed(_)
        )
    }

    /// Whether the reason is a short wait: the check looks again on a later
    /// frame (as it does for a busy clean tab) instead of waiting for the next
    /// focus, tab switch or dock tick, which may be far off.
    pub(crate) fn is_a_short_wait(&self) -> bool {
        matches!(self, Self::Settling | Self::Busy | Self::FileMoved)
    }

    /// Whether the log should say so: the routine waits stay quiet.
    pub(crate) fn is_worth_logging(&self) -> bool {
        self.is_final_for_this_file_state()
    }
}

/// What a merge did, for the toast.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct MergeSummary {
    /// Items that came from the file only.
    pub(crate) added: usize,
    /// Items changed or removed by the file.
    pub(crate) updated: usize,
    /// Same-property conflicts and delete-vs-modify cases decided for MINE.
    pub(crate) conflicts: usize,
    /// The merged document differs from the unsaved one (an undo step and a
    /// backup were made).
    pub(crate) document_changed: bool,
}

impl MergeSummary {
    pub(crate) fn of(report: &MergeReport, document_changed: bool) -> Self {
        Self {
            added: report.added_from_theirs,
            updated: report.updated_from_theirs + report.deleted_from_theirs,
            conflicts: report.kept_mine_on_conflict + report.deleted_vs_modified_kept,
            document_changed,
        }
    }

    /// Whether the user has anything to be told.
    pub(crate) fn is_worth_a_toast(&self) -> bool {
        self.document_changed || self.conflicts > 0
    }
}

/// Whether the file was written so recently that it may be unfinished.
/// `modified` is the file's modification time as observed; a time in the
/// future (a skewed clock) is never "settling", so it cannot block forever.
pub(crate) fn is_still_settling(observed: &DiskFingerprint, now: SystemTime) -> bool {
    let DiskFingerprint::Present { modified_nanos, .. } = observed else {
        return false;
    };
    let now_nanos = now
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    now_nanos >= *modified_nanos && now_nanos - *modified_nanos < QUIET_PERIOD.as_nanos()
}

#[cfg(test)]
#[path = "auto_merge_tests.rs"]
mod tests;
