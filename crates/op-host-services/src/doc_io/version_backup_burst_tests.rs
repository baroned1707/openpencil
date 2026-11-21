//! A burst of automatic saves must not push every older version out, while an
//! outside change is never skipped, and the version from before the session
//! survives pruning.

use super::*;
use crate::doc_io::atomic_file::create_sibling_temp;

fn scratch(tag: &str) -> PathBuf {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let dir = std::env::temp_dir().join(format!(
        "openpencil-version-burst-{tag}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch dir");
    dir
}

/// Stage `bytes` beside `destination` and commit them, as a save does.
fn commit(destination: &Path, bytes: &[u8]) {
    let (staged, mut file) = create_sibling_temp(destination).unwrap();
    std::io::Write::write_all(&mut file, bytes).unwrap();
    drop(file);
    crate::doc_io::commit_staged_document(&staged, destination).unwrap();
}

fn kept(document: &Path) -> Vec<Vec<u8>> {
    let dir = versions_dir_for_document(document).expect("settings dir");
    list_versions(&dir)
        .into_iter()
        .map(|version| std::fs::read(dir.join(version.name)).unwrap())
        .collect()
}

#[test]
fn twenty_rapid_headless_writes_keep_the_pre_burst_version_and_only_a_handful() {
    enable_version_history();
    let dir = scratch("burst");
    let document = dir.join("a.op");
    commit(&document, b"pre-burst");
    for round in 0..20 {
        with_origin(WrittenBy::Headless, || {
            commit(&document, format!("script write {round}").as_bytes())
        });
    }
    let versions = kept(&document);
    assert_eq!(
        versions,
        vec![b"pre-burst".to_vec()],
        "the pre-burst version is the one kept; the intermediate ones are not"
    );
    assert_eq!(std::fs::read(&document).unwrap(), b"script write 19");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_version_somebody_else_wrote_inside_the_burst_is_always_kept() {
    enable_version_history();
    let dir = scratch("outside");
    let document = dir.join("a.op");
    commit(&document, b"pre-burst");
    with_origin(WrittenBy::Mcp, || commit(&document, b"agent write 1"));
    // git (or another editor) rewrites the file between two saves.
    std::thread::sleep(std::time::Duration::from_millis(25));
    std::fs::write(&document, b"a merge from another worktree").unwrap();
    with_origin(WrittenBy::Mcp, || commit(&document, b"agent write 2"));
    with_origin(WrittenBy::Mcp, || commit(&document, b"agent write 3"));
    assert_eq!(
        kept(&document),
        vec![
            b"pre-burst".to_vec(),
            b"a merge from another worktree".to_vec()
        ],
        "the outside version is recoverable; the agent's own intermediates are not kept"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_users_saves_and_a_change_of_writer_are_never_coalesced() {
    enable_version_history();
    let dir = scratch("kinds");
    let document = dir.join("a.op");
    commit(&document, b"v0");
    with_origin(WrittenBy::CmdS, || commit(&document, b"v1"));
    with_origin(WrittenBy::CmdS, || commit(&document, b"v2"));
    with_origin(WrittenBy::Mcp, || commit(&document, b"v3"));
    with_origin(WrittenBy::Autosave, || commit(&document, b"v4"));
    assert_eq!(
        kept(&document),
        vec![
            b"v0".to_vec(),
            b"v1".to_vec(),
            b"v2".to_vec(),
            b"v3".to_vec()
        ]
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_decision_needs_the_same_writer_a_young_burst_and_our_own_bytes() {
    let burst = |written_by: &str, at: u128| BurstStart {
        written_by: written_by.into(),
        at_millis: at,
    };
    let now = 1_000_000;
    let yes = may_coalesce(
        WrittenBy::Headless,
        Some(&burst("headless", now - 7_000)),
        now,
        true,
    );
    assert!(yes);
    for (label, outcome) in [
        (
            "an old burst",
            may_coalesce(
                WrittenBy::Headless,
                Some(&burst("headless", now - 61_000)),
                now,
                true,
            ),
        ),
        (
            "another kind of writer",
            may_coalesce(
                WrittenBy::Headless,
                Some(&burst("mcp", now - 1_000)),
                now,
                true,
            ),
        ),
        (
            "bytes that are not ours",
            may_coalesce(
                WrittenBy::Headless,
                Some(&burst("headless", now - 1_000)),
                now,
                false,
            ),
        ),
        (
            "no sidecar",
            may_coalesce(WrittenBy::Headless, None, now, true),
        ),
        (
            "a user's own save",
            may_coalesce(
                WrittenBy::CmdS,
                Some(&burst("cmd-s", now - 1_000)),
                now,
                true,
            ),
        ),
    ] {
        assert!(!outcome, "{label} must not coalesce");
    }
}

#[test]
fn the_oldest_version_of_the_session_is_never_pruned_and_still_counts_in_the_bound() {
    let dir = scratch("session-oldest");
    let history = dir.join("history");
    let document = dir.join("a.op");
    let limits = Limits {
        max_versions: 3,
        ..Limits::default()
    };
    for round in 0..8 {
        std::fs::write(&document, format!("content {round}")).unwrap();
        backup_existing(&history, &document, WrittenBy::CmdS, &limits).unwrap();
    }
    let folder = versions_dir_in(&history, &document);
    let contents: Vec<String> = list_versions(&folder)
        .into_iter()
        .map(|version| {
            String::from_utf8(std::fs::read(folder.join(version.name)).unwrap()).unwrap()
        })
        .collect();
    assert_eq!(
        contents,
        vec!["content 0", "content 6", "content 7"],
        "the bound of 3 holds, with the session's first version among them"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_default_bounds_still_hold_with_a_protected_version() {
    let dir = scratch("default-bounds");
    let history = dir.join("history");
    let document = dir.join("a.op");
    for round in 0..30 {
        std::fs::write(&document, format!("content {round}")).unwrap();
        backup_existing(&history, &document, WrittenBy::CmdS, &Limits::default()).unwrap();
    }
    let names = list_versions(&versions_dir_in(&history, &document));
    assert_eq!(names.len(), DEFAULT_MAX_VERSIONS);
    // Total size: the same rule across files, with the protected one kept.
    let other = dir.join("b.op");
    let tight = Limits {
        max_total_bytes: 40,
        ..Limits::default()
    };
    for round in 0..6 {
        std::fs::write(&other, format!("other content number {round}")).unwrap();
        backup_existing(&history, &other, WrittenBy::CmdS, &tight).unwrap();
    }
    let other_versions = list_versions(&versions_dir_in(&history, &other));
    let first = &other_versions[0];
    let first_bytes = std::fs::read(versions_dir_in(&history, &other).join(&first.name)).unwrap();
    assert_eq!(
        first_bytes, b"other content number 0",
        "protected from the size prune"
    );
    let _ = std::fs::remove_dir_all(dir);
}
