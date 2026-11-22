use super::*;
use op_editor_core::EditorState;

fn scratch(tag: &str) -> PathBuf {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let dir = std::env::temp_dir().join(format!(
        "openpencil-premerge-{tag}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch dir");
    dir
}

fn state_named(name: &str) -> EditorState {
    let mut state = EditorState::starter();
    state.doc.name = Some(name.to_string());
    state
}

#[test]
fn the_backup_holds_the_unsaved_document_as_a_loadable_file() {
    let dir = scratch("holds");
    let history = dir.join("history");
    let document = dir.join("design.op");
    let state = state_named("unsaved edits");

    let backup =
        write_premerge_backup_in(&history, &document, &CanonicalSaveSnapshot::capture(&state))
            .expect("backup");

    assert!(backup.starts_with(versions_dir_in(&history, &document).join("premerge")));
    let loaded = super::super::load_editor_state(&backup, op_editor_core::Locale::EnUs)
        .expect("a backup is a real document");
    assert_eq!(loaded.doc.name.as_deref(), Some("unsaved edits"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&backup).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "owner only");
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn only_the_newest_few_backups_stay_and_real_versions_are_not_touched() {
    let dir = scratch("prune");
    let history = dir.join("history");
    let document = dir.join("design.op");
    let versions = versions_dir_in(&history, &document);
    std::fs::create_dir_all(&versions).unwrap();
    std::fs::write(versions.join("20200101T000000000Z-3.op"), b"old").unwrap();

    let mut made = Vec::new();
    for index in 0..(KEEP_PREMERGE_VERSIONS + 3) {
        let state = state_named(&format!("edit {index}"));
        made.push(
            write_premerge_backup_in(&history, &document, &CanonicalSaveSnapshot::capture(&state))
                .unwrap(),
        );
    }

    let kept: Vec<_> = std::fs::read_dir(versions.join("premerge"))
        .unwrap()
        .flatten()
        .map(|entry| entry.path())
        .collect();
    assert_eq!(kept.len(), KEEP_PREMERGE_VERSIONS);
    assert!(kept.contains(made.last().unwrap()), "the newest stays");
    assert!(!made[0].exists(), "the oldest went");
    assert!(
        versions.join("20200101T000000000Z-3.op").exists(),
        "a kept version of the file itself is outside this cap"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn an_unusable_history_folder_is_an_error_not_a_silent_skip() {
    let dir = scratch("unsafe");
    let history = dir.join("history");
    // A plain file where the history folder should be.
    std::fs::write(&history, b"not a directory").unwrap();
    let state = state_named("x");
    let result = write_premerge_backup_in(
        &history,
        &dir.join("design.op"),
        &CanonicalSaveSnapshot::capture(&state),
    );
    assert!(
        matches!(result, Err(PremergeError::Folder(_))),
        "{result:?}"
    );
    let _ = std::fs::remove_dir_all(dir);
}
