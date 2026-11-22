use super::*;

fn present(modified: SystemTime) -> DiskFingerprint {
    DiskFingerprint::Present {
        len: 10,
        modified_nanos: modified.duration_since(UNIX_EPOCH).unwrap().as_nanos(),
        inode: 1,
    }
}

#[test]
fn a_file_written_a_moment_ago_is_still_settling_and_an_older_one_is_not() {
    let now = UNIX_EPOCH + Duration::from_secs(1_000_000);
    assert!(is_still_settling(
        &present(now - Duration::from_millis(200)),
        now
    ));
    assert!(!is_still_settling(
        &present(now - Duration::from_millis(1_001)),
        now
    ));
    assert!(!is_still_settling(
        &present(now - Duration::from_secs(60)),
        now
    ));
}

#[test]
fn a_clock_skewed_into_the_future_never_blocks_a_merge() {
    let now = UNIX_EPOCH + Duration::from_secs(1_000_000);
    assert!(!is_still_settling(
        &present(now + Duration::from_secs(30)),
        now
    ));
    assert!(!is_still_settling(&DiskFingerprint::Missing, now));
    assert!(!is_still_settling(&DiskFingerprint::Stale, now));
}

#[test]
fn the_summary_counts_what_the_toast_says() {
    let report = MergeReport {
        added_from_theirs: 3,
        updated_from_theirs: 2,
        deleted_from_theirs: 1,
        kept_mine_on_conflict: 4,
        deleted_vs_modified_kept: 1,
        remapped_ids: Vec::new(),
    };
    let summary = MergeSummary::of(&report, true);
    assert_eq!(
        (summary.added, summary.updated, summary.conflicts),
        (3, 3, 5)
    );
    assert!(summary.is_worth_a_toast());
    assert!(!MergeSummary::of(&MergeReport::default(), false).is_worth_a_toast());
    assert!(
        MergeSummary::of(
            &MergeReport {
                kept_mine_on_conflict: 1,
                ..MergeReport::default()
            },
            false
        )
        .is_worth_a_toast(),
        "a conflict decided for MINE is worth telling even when nothing changed"
    );
}

#[test]
fn only_a_decline_that_would_repeat_is_remembered() {
    assert!(MergeDecline::TheirsUnparsable("x".into()).is_final_for_this_file_state());
    assert!(
        MergeDecline::Aborted(MergeAbort::TabsChangedOnBothSides("t".into()))
            .is_final_for_this_file_state()
    );
    for transient in [
        MergeDecline::Busy,
        MergeDecline::RunLive,
        MergeDecline::Settling,
        MergeDecline::FileMoved,
        MergeDecline::SaveInFlight,
    ] {
        assert!(!transient.is_final_for_this_file_state(), "{transient}");
    }
}
