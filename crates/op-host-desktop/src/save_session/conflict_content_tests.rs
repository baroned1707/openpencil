//! A file that only LOOKS changed (touched, or rewritten with the same bytes by
//! git) never produces a prompt; a real change explains itself and offers to
//! keep the user's version as a copy. Headless: the dialog answers are injected.

use super::super::conflict::SaveConflict;
use super::tests::{
    app_with_file, kept_versions, rewrite_externally, save, saved_name, FakeUi, EXTERNAL,
};
use super::*;
use crate::recovery_host::test_support::*;
use op_editor_core::EditorState;
use op_host_services::content_hash::hash_file;
use op_host_services::disk_fingerprint::DiskFingerprint;
use op_host_services::doc_io::version_backup::enable_version_history;

fn set_mtime_ahead(path: &Path) {
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(300);
    std::fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(later)
        .unwrap();
}

/// What `git checkout` does to a tracked file: a new file with the same bytes.
fn rename_over_with_same_bytes(path: &Path) {
    let replacement = path.with_extension("op.tmp");
    std::fs::copy(path, &replacement).unwrap();
    std::fs::rename(&replacement, path).unwrap();
    crate::test_rewrite::make_rewrite_visible(path);
}

fn fingerprint(path: &Path) -> DiskFingerprint {
    DiskFingerprint::capture(path).unwrap()
}

/// A valid document somebody else saved over `path`.
fn external_document(path: &Path, name: &str) {
    std::thread::sleep(std::time::Duration::from_millis(25));
    let mut theirs = EditorState::starter();
    theirs.doc.name = Some(name.to_string());
    op_host_services::doc_io::save_to_path(&theirs, path).unwrap();
}

#[test]
fn the_load_records_the_hash_of_the_bytes_it_read() {
    let (app, path, work) = app_with_file("hash-at-load", "a.op");
    let baseline = app.disk_baselines.get(&path).expect("recorded");
    assert_eq!(baseline.content, Some(hash_file(&path).unwrap()));
    let _ = std::fs::remove_dir_all(work);
}

#[test]
fn a_touched_file_with_the_same_bytes_saves_without_a_prompt() {
    let (mut app, path, work) = app_with_file("touch", "a.op");
    edit_active(&mut app, "mine");
    set_mtime_ahead(&path);
    let before = app.disk_baselines.get(&path).unwrap().fingerprint;
    assert_ne!(fingerprint(&path), before, "precondition: it looks changed");
    let mut ui = FakeUi::silent();
    assert_eq!(save(&mut app, &mut ui), (true, true));
    assert!(ui.asked.is_empty());
    assert_eq!(saved_name(&path).as_deref(), Some("mine"));
    let _ = std::fs::remove_dir_all(work);
}

#[test]
fn a_rename_over_with_identical_bytes_saves_without_a_prompt() {
    let (mut app, path, work) = app_with_file("rename-over", "a.op");
    edit_active(&mut app, "mine");
    let before = app.disk_baselines.get(&path).unwrap().fingerprint;
    rename_over_with_same_bytes(&path);
    assert_ne!(fingerprint(&path), before, "a new inode: it looks changed");
    let mut ui = FakeUi::silent();
    assert_eq!(save(&mut app, &mut ui), (true, true));
    assert!(ui.asked.is_empty());
    assert_eq!(saved_name(&path).as_deref(), Some("mine"));
    let _ = std::fs::remove_dir_all(work);
}

#[test]
fn the_record_written_by_a_save_also_survives_a_touch() {
    // The owner's order of events: Cmd+S, then git rewrites the same bytes,
    // then Cmd+S again.
    let (mut app, path, work) = app_with_file("save-then-touch", "a.op");
    edit_active(&mut app, "first");
    let mut ui = FakeUi::silent();
    assert_eq!(save(&mut app, &mut ui), (true, true));
    assert_eq!(
        app.disk_baselines.get(&path).unwrap().content,
        Some(hash_file(&path).unwrap()),
        "the save recorded the hash of the bytes it wrote"
    );
    rename_over_with_same_bytes(&path);
    edit_active(&mut app, "second");
    assert_eq!(save(&mut app, &mut ui), (true, true));
    assert!(ui.asked.is_empty());
    assert_eq!(saved_name(&path).as_deref(), Some("second"));
    let _ = std::fs::remove_dir_all(work);
}

#[test]
fn a_file_that_already_holds_my_version_needs_no_prompt() {
    let (mut app, path, work) = app_with_file("same-as-mine", "a.op");
    edit_active(&mut app, "mine");
    // Somebody else produced exactly what this save would write.
    std::thread::sleep(std::time::Duration::from_millis(25));
    op_host_services::doc_io::save_to_path(app.host.editor_state(), &path).unwrap();
    let mut ui = FakeUi::silent();
    assert_eq!(save(&mut app, &mut ui), (true, true));
    assert!(ui.asked.is_empty());
    let _ = std::fs::remove_dir_all(work);
}

#[test]
fn a_real_change_still_asks_and_the_question_carries_the_facts() {
    let (mut app, path, work) = app_with_file("real-change", "a.op");
    edit_active(&mut app, "mine");
    rewrite_externally(&path, EXTERNAL);
    let mut ui = FakeUi::answering(&[ConflictChoice::Cancel]);
    assert_eq!(save(&mut app, &mut ui), (false, true));
    assert_eq!(ui.asked, vec![SaveConflict::ChangedOnDisk]);
    let (copy_name, git_moved, facts) = &ui.own_questions[0];
    assert_eq!(copy_name, "a-copy.op");
    assert!(!git_moved, "no repository here: no hint");
    assert_eq!(
        facts.disk,
        fingerprint(&path),
        "the question knows how big the disk file is"
    );
    assert!(
        facts.would_write_len.is_some_and(|len| len > 0),
        "and how big my version is"
    );
    assert!(facts.baseline_recorded_at.is_some());
    let _ = std::fs::remove_dir_all(work);
}

#[test]
fn the_git_hint_shows_when_git_moved_head_after_the_record() {
    let (mut app, path, work) = app_with_file("git-hint", "a.op");
    let log = work.join(".git/logs");
    std::fs::create_dir_all(&log).unwrap();
    std::fs::write(work.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
    std::fs::write(log.join("HEAD"), "x").unwrap();
    edit_active(&mut app, "mine");
    // The log is written after the editor recorded the file.
    std::thread::sleep(std::time::Duration::from_millis(25));
    std::fs::write(log.join("HEAD"), "y").unwrap();
    rewrite_externally(&path, EXTERNAL);
    let mut ui = FakeUi::answering(&[ConflictChoice::Cancel]);
    let _ = save(&mut app, &mut ui);
    assert!(ui.own_questions[0].1, "git moved HEAD after the record");
    let _ = std::fs::remove_dir_all(work);
}

#[test]
fn yes_keeps_my_version_as_a_copy_and_loads_the_disk_version() {
    enable_version_history();
    let (mut app, path, work) = app_with_file("keep-mine", "a.op");
    edit_active(&mut app, "mine");
    external_document(&path, "theirs");
    let theirs = std::fs::read(&path).unwrap();
    let mut ui = FakeUi::answering(&[ConflictChoice::KeepMineAsCopyAndReload]);
    assert_eq!(save(&mut app, &mut ui), (true, true));

    let copy = work.join("a-copy.op");
    assert_eq!(
        saved_name(&copy).as_deref(),
        Some("mine"),
        "nothing is lost"
    );
    assert_eq!(
        std::fs::read(&path).unwrap(),
        theirs,
        "the disk file is untouched"
    );
    assert_eq!(
        app.host.editor_state().doc.name.as_deref(),
        Some("theirs"),
        "the tab now shows the disk version"
    );
    assert!(!app.document_is_dirty());
    assert_eq!(
        app.current_path.as_deref(),
        Some(path.as_path()),
        "still bound to the file"
    );
    // The record is the file as read: the next save is silent.
    edit_active(&mut app, "after");
    let mut silent = FakeUi::silent();
    assert_eq!(save(&mut app, &mut silent), (true, true));
    assert!(silent.asked.is_empty());
    assert_eq!(saved_name(&path).as_deref(), Some("after"));
    let _ = std::fs::remove_dir_all(work);
}

#[test]
fn the_copy_never_takes_a_name_that_exists() {
    let (mut app, path, work) = app_with_file("keep-mine-taken", "a.op");
    std::fs::write(work.join("a-copy.op"), b"taken").unwrap();
    edit_active(&mut app, "mine");
    external_document(&path, "theirs");
    let mut ui = FakeUi::answering(&[ConflictChoice::KeepMineAsCopyAndReload]);
    assert_eq!(save(&mut app, &mut ui), (true, true));
    assert_eq!(ui.own_questions[0].0, "a-copy-2.op");
    assert_eq!(std::fs::read(work.join("a-copy.op")).unwrap(), b"taken");
    assert_eq!(
        saved_name(&work.join("a-copy-2.op")).as_deref(),
        Some("mine")
    );
    let _ = std::fs::remove_dir_all(work);
}

#[test]
fn no_overwrites_the_disk_and_keeps_the_old_version_in_history() {
    enable_version_history();
    let (mut app, path, work) = app_with_file("no-overwrites", "a.op");
    edit_active(&mut app, "mine");
    rewrite_externally(&path, EXTERNAL);
    let mut ui = FakeUi::answering(&[ConflictChoice::Overwrite]);
    assert_eq!(save(&mut app, &mut ui), (true, true));
    assert_eq!(saved_name(&path).as_deref(), Some("mine"));
    assert_eq!(
        kept_versions(&path).last().map(Vec::as_slice),
        Some(EXTERNAL)
    );
    assert!(!work.join("a-copy.op").exists(), "no copy was made");
    let _ = std::fs::remove_dir_all(work);
}
