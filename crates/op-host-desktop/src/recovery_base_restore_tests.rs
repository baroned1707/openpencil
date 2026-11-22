//! A restored document continues from the file it was opened from when the
//! file still holds those bytes, and asks before overwriting when it does not
//! (or when nothing proves it).

use crate::message_dialog::Choice;
use crate::recovery_host::test_support::*;
use crate::save_session::conflict::OverwritingConflictUi;
use crate::DesktopApp;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

fn set_modified(path: &Path, when: SystemTime) {
    std::fs::OpenOptions::new()
        .write(true)
        .open(path)
        .and_then(|file| file.set_modified(when))
        .expect("set mtime");
}

fn hours_ago(hours: u64) -> SystemTime {
    SystemTime::now() - Duration::from_secs(hours * 3600)
}

/// A previous run that had `a.op` open with an unsaved edit and died.
fn crashed_previous_run(work: &Path, recovery: &Path) -> PathBuf {
    let mut previous = app_with_recovery(recovery, "Lprev", DEAD_PID);
    let path = write_document(work, "a.op");
    set_modified(&path, hours_ago(2));
    assert!(previous.open_document_tab(path.clone()));
    edit_active(&mut previous, "recovered-a");
    previous.recovery_on_exit();
    assert_eq!(entries_in(recovery).len(), 1, "{:?}", files_in(recovery));
    path
}

fn recover(recovery: &Path) -> (DesktopApp, Option<String>) {
    let mut app = app_with_recovery(recovery, "Lnew", std::process::id());
    app.host.editor_state_mut().editor_ui.locale = op_editor_core::Locale::EnUs;
    let mut body = None;
    let recovered = app.offer_recovery_with(|_, text| {
        body = Some(text.to_string());
        Some(Choice::Yes)
    });
    assert_eq!(recovered, 1);
    (app, body)
}

/// Save the recovered tab and report how many times the user was asked.
fn questions_asked_by_the_first_save(app: &mut DesktopApp, original: &Path) -> usize {
    let index = app
        .documents
        .index_of_path(original)
        .expect("bound to a.op");
    assert!(app.activate_document_slot(index));
    let mut ui = OverwritingConflictUi::default();
    assert!(app.request_background_save_with(&mut ui) && app.finish_background_saves());
    ui.asked
}

fn rewrite_manifests(recovery: &Path, edit: impl Fn(&mut serde_json::Value)) {
    for entry in entries_in(recovery) {
        let mut json: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&entry.manifest_path).unwrap()).unwrap();
        edit(&mut json);
        std::fs::write(&entry.manifest_path, serde_json::to_vec(&json).unwrap()).unwrap();
    }
}

#[test]
fn the_snapshot_records_what_the_file_looked_like() {
    let work = temp_dir("base-recorded-work");
    let recovery = temp_dir("base-recorded-store");
    crashed_previous_run(&work, &recovery);
    let entry = &entries_in(&recovery)[0];
    let base = entry.manifest.base.as_ref().expect("a base is stored");
    assert_eq!(base.sha256.len(), 64);
    assert!(base.len > 0);
}

#[test]
fn an_untitled_snapshot_has_no_base() {
    let recovery = temp_dir("base-untitled-store");
    let mut previous = app_with_recovery(&recovery, "Lprev", DEAD_PID);
    assert!(previous.open_untitled_tab());
    edit_active(&mut previous, "untitled-edit");
    previous.recovery_on_exit();
    assert!(entries_in(&recovery)
        .iter()
        .all(|entry| entry.manifest.base.is_none()));
}

#[test]
fn an_unchanged_file_makes_the_restored_document_a_clean_continuation() {
    let work = temp_dir("base-clean-work");
    let recovery = temp_dir("base-clean-store");
    let original = crashed_previous_run(&work, &recovery);

    let (mut app, body) = recover(&recovery);

    assert!(!body.expect("asked").contains("changed since"));
    // The record is the file as it is, with the hash of the bytes the edits
    // were made on, and the per-frame sweep leaves it alone.
    let record = app.disk_baselines.get(&original).expect("recorded");
    assert!(record.is_known() && record.content.is_some());
    app.sweep_disk_baselines();
    assert_eq!(app.disk_baselines.get(&original), Some(record));
    assert_eq!(questions_asked_by_the_first_save(&mut app, &original), 0);
    let saved =
        op_host_services::doc_io::load_editor_state(&original, op_editor_core::Locale::EnUs)
            .expect("saved file loads");
    assert_eq!(saved.doc.name.as_deref(), Some("recovered-a"));
}

#[test]
fn a_file_only_touched_since_the_snapshot_is_still_a_continuation() {
    let work = temp_dir("base-touched-work");
    let recovery = temp_dir("base-touched-store");
    let original = crashed_previous_run(&work, &recovery);
    // What a `git checkout` of the same content does: a later modification
    // time, the same bytes. The old rule opened this as an untitled copy.
    set_modified(&original, SystemTime::now() + Duration::from_secs(120));

    let (mut app, _) = recover(&recovery);

    assert_eq!(questions_asked_by_the_first_save(&mut app, &original), 0);
}

#[test]
fn a_continuation_keeps_its_proof_in_the_replacement_snapshot() {
    let work = temp_dir("base-twice-work");
    let recovery = temp_dir("base-twice-store");
    crashed_previous_run(&work, &recovery);

    let (app, _) = recover(&recovery);
    drop(app);

    let entries = entries_in(&recovery);
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].manifest.launch_id, "Lnew");
    assert!(
        entries[0].manifest.base.is_some(),
        "a second crash must not lose the base"
    );
}

#[test]
fn a_changed_file_older_than_the_snapshot_is_bound_and_asks_and_says_why() {
    let work = temp_dir("base-differs-work");
    let recovery = temp_dir("base-differs-store");
    let original = crashed_previous_run(&work, &recovery);
    // Somebody else's version, with a modification time before the snapshot.
    std::fs::write(
        &original,
        br#"{"version":"1.0.0","children":[],"name":"theirs"}"#,
    )
    .unwrap();
    set_modified(&original, hours_ago(1));

    let (mut app, body) = recover(&recovery);

    assert!(body
        .expect("asked")
        .contains("a.op (the file on disk changed since the snapshot"),);
    assert_eq!(questions_asked_by_the_first_save(&mut app, &original), 1);
}

#[test]
fn a_manifest_from_before_the_base_existed_stays_unverified() {
    let work = temp_dir("base-old-work");
    let recovery = temp_dir("base-old-store");
    let original = crashed_previous_run(&work, &recovery);
    rewrite_manifests(&recovery, |json| {
        json.as_object_mut().unwrap().remove("base");
    });

    let (mut app, body) = recover(&recovery);

    assert!(
        !body.expect("asked").contains("changed since"),
        "nothing says the file changed: it is simply unproven"
    );
    assert_eq!(questions_asked_by_the_first_save(&mut app, &original), 1);
}

#[test]
fn a_continuation_gets_the_file_as_its_merge_base_and_a_changed_file_does_not() {
    let work = temp_dir("base-merge-work");
    let recovery = temp_dir("base-merge-store");
    let original = crashed_previous_run(&work, &recovery);

    let (app, _) = recover(&recovery);

    let record = app.disk_baselines.get(&original).expect("recorded");
    let base = app
        .disk_baselines
        .bases
        .paired(&original, &record)
        .expect("the file the edits were made on is the base");
    assert_ne!(
        base.materialize().name.as_deref(),
        Some("recovered-a"),
        "the base is the file, not the recovered edits"
    );

    // A file that differs from the snapshot's base proves nothing: no base.
    let work = temp_dir("base-merge-changed-work");
    let recovery = temp_dir("base-merge-changed-store");
    let original = crashed_previous_run(&work, &recovery);
    std::fs::write(&original, b"{\"version\":\"1.0\",\"children\":[]}").unwrap();
    set_modified(&original, SystemTime::now() + Duration::from_secs(120));
    let (app, _) = recover(&recovery);
    assert_eq!(app.disk_baselines.bases.len(), 0);
}
