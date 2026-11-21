//! The record of a finished save is what the writer saw at the rename, never a
//! later read of the file.

use super::*;
use op_host_services::content_hash::hash_file;
use op_host_services::disk_fingerprint::{check_unchanged, DiskCheckError, DiskFingerprint};

fn temp_op_path(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "openpencil-baseline-at-rename-{tag}-{}-{}.op",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ))
}

fn completed_save(path: &Path, state: &EditorState) -> SaveCompletion {
    let mut session = SaveSession::new();
    assert_eq!(
        session.enqueue(state, 0, path.to_path_buf(), false, None),
        EnqueueOutcome::Started
    );
    let completion = session.wait_next().expect("save completion");
    assert!(completion.result.is_ok(), "{:?}", completion.result);
    completion
}

#[test]
fn the_worker_reports_exactly_the_file_it_wrote() {
    let path = temp_op_path("exact");
    let completion = completed_save(&path, &EditorState::new());
    let baseline = completion
        .baseline
        .expect("a finished save carries a baseline");
    assert_eq!(
        baseline.fingerprint,
        DiskFingerprint::capture(&path).unwrap()
    );
    assert_eq!(baseline.content, Some(hash_file(&path).unwrap()));
    let _ = std::fs::remove_file(path);
}

#[test]
fn a_write_after_the_save_is_not_swallowed_by_the_completion() {
    let path = temp_op_path("swallow");
    let completion = completed_save(&path, &EditorState::new());
    // Somebody else writes after the rename and before the UI thread applies
    // the completion.
    std::thread::sleep(std::time::Duration::from_millis(20));
    std::fs::write(&path, b"{\"git\":\"checkout\"}").unwrap();

    let mut app = crate::DesktopApp::new(None);
    app.apply_save_completion(completion);

    let recorded = app.disk_baselines.get(&path).expect("recorded");
    assert_eq!(
        check_unchanged(&recorded, &path, || None),
        Err(DiskCheckError::Changed),
        "the next save must see the foreign write"
    );
    let _ = std::fs::remove_file(path);
}

#[test]
fn a_completion_that_cannot_vouch_for_the_file_makes_the_next_save_ask() {
    let path = temp_op_path("stale");
    let mut completion = completed_save(&path, &EditorState::new());
    completion.baseline = None;
    let mut app = crate::DesktopApp::new(None);
    app.apply_save_completion(completion);
    assert!(!app.disk_baselines.get(&path).expect("recorded").is_known());
    let _ = std::fs::remove_file(path);
}

#[test]
fn a_stale_record_leaves_the_changed_on_disk_mark_alone() {
    let path = temp_op_path("mark");
    std::fs::write(&path, b"{}").unwrap();
    let mut baselines = crate::disk_baseline_host::DiskBaselines::default();
    baselines.external.mark(&path);
    baselines.record(&path, DiskBaseline::stale());
    assert!(baselines.external.is_marked(&path));
    baselines.record_from_disk(&path);
    assert!(!baselines.external.is_marked(&path));
    let _ = std::fs::remove_file(path);
}
