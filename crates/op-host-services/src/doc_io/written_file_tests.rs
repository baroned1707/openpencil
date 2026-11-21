//! The destination is observed at the rename, so a third party's write that
//! lands right after it is never swallowed into the record.

use super::*;
use crate::disk_fingerprint::{check_unchanged, DiskCheckError};
use crate::doc_io::{
    copy_clean_document_with_editor_meta_to_path_observed, save_snapshot_to_path_observed,
    save_to_path_observed, CanonicalSaveSnapshot,
};
use op_editor_core::EditorState;

fn scratch(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "openpencil-written-file-{tag}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn an_undisturbed_save_is_recorded_as_exactly_what_is_on_disk() {
    let dir = scratch("plain");
    let file = dir.join("a.op");
    let written = save_to_path_observed(&EditorState::starter(), &file).expect("saves");
    assert_eq!(
        written.fingerprint,
        DiskFingerprint::capture(&file).unwrap(),
        "the temp file's metadata survives the rename"
    );
    assert_eq!(written.hash, hash_file(&file).unwrap());
    assert_eq!(written.len, std::fs::metadata(&file).unwrap().len());
    assert_eq!(check_unchanged(&written.baseline(), &file, || None), Ok(()));
}

#[test]
fn a_write_landing_between_the_rename_and_the_observation_is_not_swallowed() {
    let dir = scratch("race");
    let file = dir.join("a.op");
    let state = EditorState::starter();
    save_to_path_observed(&state, &file).expect("first save");
    after_rename_hook::install(&file, |path| {
        std::fs::write(path, b"{\"somebody\":\"else\"}").unwrap();
    });
    let written = save_to_path_observed(&state, &file).expect("second save");
    assert_eq!(
        written.fingerprint,
        DiskFingerprint::Stale,
        "the file is no longer the one that was written"
    );
    assert!(!written.baseline().is_known());
    assert_eq!(
        check_unchanged(&written.baseline(), &file, || None),
        Err(DiskCheckError::Changed),
        "the next save must ask"
    );
}

#[test]
fn a_same_length_foreign_write_is_caught_by_its_bytes() {
    let dir = scratch("same-length");
    let file = dir.join("a.op");
    let state = EditorState::starter();
    save_to_path_observed(&state, &file).expect("first save");
    let own_len = std::fs::metadata(&file).unwrap().len() as usize;
    after_rename_hook::install(&file, move |path| {
        std::fs::write(path, vec![b' '; own_len]).unwrap();
    });
    let written = save_to_path_observed(&state, &file).expect("second save");
    assert_eq!(written.fingerprint, DiskFingerprint::Stale);
}

#[test]
fn an_identical_rewrite_in_that_window_is_not_a_conflict() {
    let dir = scratch("identical");
    let file = dir.join("a.op");
    let state = EditorState::starter();
    save_to_path_observed(&state, &file).expect("first save");
    after_rename_hook::install(&file, |path| {
        // What a `git checkout` of the same content does: new inode, new mtime.
        let bytes = std::fs::read(path).unwrap();
        std::fs::remove_file(path).unwrap();
        std::fs::write(path, bytes).unwrap();
    });
    let written = save_to_path_observed(&state, &file).expect("second save");
    assert_ne!(written.fingerprint, DiskFingerprint::Stale);
    assert_eq!(
        written.fingerprint,
        DiskFingerprint::capture(&file).unwrap()
    );
    assert_eq!(check_unchanged(&written.baseline(), &file, || None), Ok(()));
}

#[test]
fn a_write_after_the_save_reads_as_a_change() {
    let dir = scratch("after");
    let file = dir.join("a.op");
    let written = save_to_path_observed(&EditorState::starter(), &file).expect("saves");
    std::thread::sleep(std::time::Duration::from_millis(20));
    std::fs::write(&file, b"{\"later\":true}").unwrap();
    assert_eq!(
        check_unchanged(&written.baseline(), &file, || None),
        Err(DiskCheckError::Changed)
    );
}

#[test]
fn the_snapshot_and_the_clean_copy_writers_observe_too() {
    let dir = scratch("writers");
    let state = EditorState::starter();
    let snapshot = CanonicalSaveSnapshot::capture(&state);
    let file = dir.join("snapshot.op");
    let written = save_snapshot_to_path_observed(&snapshot, &file).expect("snapshot save");
    assert_eq!(
        written.fingerprint,
        DiskFingerprint::capture(&file).unwrap()
    );

    let copy = dir.join("copy.op");
    let meta = op_pen_loader::EditorMeta::from_state(&state);
    let copied = copy_clean_document_with_editor_meta_to_path_observed(&file, &copy, meta)
        .expect("clean copy");
    assert_eq!(copied.fingerprint, DiskFingerprint::capture(&copy).unwrap());
    assert_eq!(copied.hash, hash_file(&copy).unwrap());

    after_rename_hook::install(&copy, |path| {
        std::fs::write(path, b"{}").unwrap();
    });
    let meta = op_pen_loader::EditorMeta::from_state(&state);
    let raced = copy_clean_document_with_editor_meta_to_path_observed(&file, &copy, meta)
        .expect("clean copy again");
    assert_eq!(raced.fingerprint, DiskFingerprint::Stale);
}
