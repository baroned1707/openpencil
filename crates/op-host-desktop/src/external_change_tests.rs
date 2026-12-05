use op_host_services::disk_fingerprint::DiskBaseline;
use op_host_services::disk_verdict::ChangedFacts;

use super::*;

fn present(len: u64) -> DiskFingerprint {
    DiskFingerprint::Present {
        len,
        modified_nanos: 1,
        inode: 1,
    }
}

fn changed() -> DiskVerdict {
    DiskVerdict::Changed(ChangedFacts {
        current: present(2),
        would_write_len: None,
    })
}

#[test]
fn nothing_happens_unless_the_file_really_changed() {
    let idle = TabFacts::default();
    for verdict in [
        DiskVerdict::Unchanged,
        DiskVerdict::Touched(DiskBaseline::stale()),
        DiskVerdict::Missing,
        DiskVerdict::Unreadable("denied".into()),
    ] {
        assert_eq!(
            decide(&verdict, &idle),
            ExternalAction::Nothing,
            "{verdict:?}"
        );
    }
}

#[test]
fn a_clean_tab_reloads_and_a_tab_with_something_to_lose_is_only_marked() {
    assert_eq!(
        decide(&changed(), &TabFacts::default()),
        ExternalAction::Reload
    );
    for tab in [
        TabFacts {
            dirty: true,
            ..Default::default()
        },
        TabFacts {
            live_run: true,
            ..Default::default()
        },
        TabFacts {
            collaboration_bound: true,
            ..Default::default()
        },
    ] {
        assert_eq!(
            decide(&changed(), &tab),
            ExternalAction::MarkChanged,
            "{tab:?}"
        );
    }
}

#[test]
fn a_save_in_flight_or_a_busy_editor_defers_instead_of_replacing() {
    let saving = TabFacts {
        save_in_flight: true,
        dirty: true,
        ..Default::default()
    };
    assert_eq!(decide(&changed(), &saving), ExternalAction::Retry);
    let busy = TabFacts {
        busy: true,
        ..Default::default()
    };
    assert_eq!(decide(&changed(), &busy), ExternalAction::Retry);
    // A dirty tab is never reloaded, however busy.
    let busy_and_dirty = TabFacts {
        busy: true,
        dirty: true,
        ..Default::default()
    };
    assert_eq!(
        decide(&changed(), &busy_and_dirty),
        ExternalAction::MarkChanged
    );
}

#[test]
fn a_changed_state_is_not_read_again_until_the_file_moves_on() {
    let path = PathBuf::from("/p/a.op");
    let mut watch = ExternalWatch::default();
    watch.note_changed(&path, present(2));
    watch.mark(&path);
    assert!(watch.is_marked(&path));
    assert!(watch.is_known_changed(&path, present(2)));
    assert!(!watch.is_known_changed(&path, present(3)));
    watch.clear(&path);
    assert!(!watch.is_marked(&path) && !watch.is_known_changed(&path, present(2)));
}

#[test]
fn the_queue_checks_the_asked_for_tab_first_and_forgets_closed_files() {
    let (a, b, c) = (
        PathBuf::from("/p/a.op"),
        PathBuf::from("/p/b.op"),
        PathBuf::from("/p/c.op"),
    );
    let mut watch = ExternalWatch::default();
    watch.request_all(&[a.clone(), b.clone(), c.clone()]);
    watch.request_first(&c);
    assert_eq!(watch.next(), Some(c.clone()));
    watch.defer(c.clone());
    assert_eq!(watch.next(), Some(a.clone()));
    assert_eq!(watch.next(), Some(b));
    assert!(
        !watch.has_pending(),
        "a deferred path waits for the requeue"
    );
    watch.requeue_deferred();
    assert_eq!(watch.next(), Some(c));
    watch.request_all(std::slice::from_ref(&a));
    watch.retain_open(&[]);
    assert!(!watch.has_pending());
    assert!(watch.scan_advanced(4));
    assert!(!watch.scan_advanced(4));
}
