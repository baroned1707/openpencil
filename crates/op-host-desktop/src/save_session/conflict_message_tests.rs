use super::*;

fn question(conflict: SaveConflict, would_write_len: Option<u64>, git: bool) -> OwnFileQuestion {
    let changed_at = UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    OwnFileQuestion {
        name: "design.op".into(),
        conflict,
        facts: ConflictFacts {
            disk: DiskFingerprint::Present {
                len: 17_577_413,
                modified_nanos: 1_700_000_000_000_000_000,
                inode: 7,
            },
            would_write_len,
            baseline_recorded_at: Some(changed_at),
        },
        git_head_moved: git,
        copy_name: "design-copy.op".into(),
        now: changed_at + Duration::from_secs(5 * 60 + 10),
    }
}

#[test]
fn sizes_read_like_a_file_manager() {
    assert_eq!(format_size(17_577_413), "17.6 MB");
    assert_eq!(format_size(12_800_000), "12.8 MB");
    assert_eq!(format_size(812_400), "812 KB");
    assert_eq!(format_size(300), "300 B");
}

#[test]
fn the_age_uses_the_largest_whole_unit() {
    let from = UNIX_EPOCH;
    let after = |seconds| time_ago(Locale::EnUs, from, from + Duration::from_secs(seconds));
    assert_eq!(after(20), "just now");
    assert_eq!(after(5 * 60 + 10), "5m ago");
    assert_eq!(after(3 * 3600 + 5), "3h ago");
    assert_eq!(after(2 * 86_400), "2d ago");
}

#[test]
fn a_changed_file_says_when_how_big_and_what_each_button_does() {
    let body = own_file_body(
        Locale::EnUs,
        &question(SaveConflict::ChangedOnDisk, Some(12_800_000), false),
    );
    assert!(body.contains("\"design.op\" changed on disk at "), "{body}");
    assert!(body.contains("(5m ago)"), "{body}");
    assert!(body.contains("17.6 MB"), "{body}");
    assert!(body.contains("12.8 MB"), "{body}");
    assert!(
        !body.contains("git"),
        "no hint without git activity: {body}"
    );
    assert!(body.contains("Yes = "), "{body}");
    assert!(body.contains("design-copy.op"), "the copy name: {body}");
    assert!(body.contains("No = "), "{body}");
    assert!(body.contains("Cancel = "), "{body}");
    assert!(
        body.contains("version history"),
        "overwrite says the disk version is kept: {body}"
    );
}

#[test]
fn the_git_hint_appears_only_with_git_activity() {
    let with = own_file_body(
        Locale::EnUs,
        &question(SaveConflict::ChangedOnDisk, None, true),
    );
    assert!(with.contains("git"), "{with}");
    // Without the editor's own size, only the disk size is shown.
    assert!(
        with.contains("17.6 MB") && !with.contains("Your version"),
        "{with}"
    );
}

#[test]
fn an_unconfirmed_file_still_names_the_file_and_the_buttons() {
    let body = own_file_body(
        Locale::EnUs,
        &question(SaveConflict::Unconfirmed, None, false),
    );
    assert!(body.contains("\"design.op\""), "{body}");
    assert!(body.contains("Yes = ") && body.contains("No = ") && body.contains("Cancel = "));
}

#[test]
fn the_clock_has_the_hh_mm_ss_shape() {
    let text = clock_time(UNIX_EPOCH + Duration::from_secs(1_700_000_000));
    let parts: Vec<&str> = text.split(':').collect();
    assert_eq!(parts.len(), 3, "{text}");
    assert!(parts.iter().all(|part| part.len() == 2), "{text}");
}
