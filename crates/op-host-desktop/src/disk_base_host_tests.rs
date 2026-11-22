//! The BASE of a merge: taken from a clean tab, from an acknowledged save, kept
//! across a touch, dropped with the tab, and a faithful round trip of what the
//! writer wrote. Nested in `document_runs_tests` for its fixtures.

use super::auto_merge_fixtures::*;
use super::*;
use op_host_services::disk_fingerprint::DiskFingerprint;

const FRAMES: [(&str, &str); 3] = [("a", "A"), ("b", "B"), ("c", "C")];

fn base_pairs(app: &DesktopApp, path: &Path) -> Option<Vec<(String, String)>> {
    let baseline = app.disk_baselines.get(path)?;
    let base = app.disk_baselines.bases.paired(path, &baseline)?;
    Some(root_pairs(&base.materialize()))
}

#[test]
fn an_opened_tab_gets_the_document_it_read_as_its_base() {
    let _guard = lock();
    let (app, path, dir) = app_on_frames("base-open", &FRAMES);
    let baseline = app.disk_baselines.get(&path).unwrap();
    assert!(baseline.content.is_some(), "the load hashed the bytes");
    assert_eq!(base_pairs(&app, &path), Some(live_pairs(&app)));
    assert_eq!(base_pairs(&app, &path).unwrap().len(), 3);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_tab_that_is_dirty_before_it_has_a_base_never_gets_one() {
    let _guard = lock();
    let dir = temp_dir("base-dirty-first");
    let path = dir.join("doc.op");
    write_frames(&path, &FRAMES);
    let mut app = DesktopApp::new(None);
    assert!(app.open_document_tab(path.clone()));
    // Edited before the first frame swept: the live document is no longer the
    // file, so it cannot stand in for it.
    rename_live(&mut app, "a", "A-mine");
    app.sweep_disk_baselines();
    assert_eq!(base_pairs(&app, &path), None);
    assert_eq!(app.disk_baselines.bases.len(), 0);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn an_acknowledged_save_makes_the_written_document_the_base() {
    let _guard = lock();
    let (mut app, path, dir) = app_on_frames("base-save", &FRAMES);
    rename_live(&mut app, "a", "A-saved");
    app.sweep_disk_baselines();
    assert_eq!(
        base_pairs(&app, &path).map(|pairs| pairs[0].1.clone()),
        Some("A".to_string()),
        "the base is still the file as it was read"
    );
    assert!(app.request_background_save());
    assert!(app.finish_background_saves());
    // The very document the worker wrote is the base: no copy of the live tab.
    assert_eq!(
        base_pairs(&app, &path).map(|pairs| pairs[0].1.clone()),
        Some("A-saved".to_string())
    );
    // And it is what the loader reads back from the bytes.
    assert_eq!(base_pairs(&app, &path), Some(file_pairs(&path)));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_touched_file_keeps_its_base() {
    let _guard = lock();
    let (mut app, path, dir) = app_on_frames("base-touch", &FRAMES);
    let before = base_pairs(&app, &path);
    std::thread::sleep(std::time::Duration::from_millis(25));
    let replacement = path.with_extension("op.tmp");
    std::fs::copy(&path, &replacement).unwrap();
    std::fs::rename(&replacement, &path).unwrap();
    check_all(&mut app);
    assert_eq!(
        app.disk_baselines.get(&path).unwrap().fingerprint,
        DiskFingerprint::capture(&path).unwrap(),
        "the record followed the touch"
    );
    assert_eq!(base_pairs(&app, &path), before);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_clean_reload_replaces_the_base_with_what_it_read() {
    let _guard = lock();
    let (mut app, path, dir) = app_on_frames("base-reload", &FRAMES);
    rewrite_settled(&path, &[("a", "A"), ("b", "B-theirs"), ("c", "C")]);
    assert!(check_all(&mut app));
    app.sweep_disk_baselines();
    assert_eq!(live_pairs(&app)[1], pair("b", "B-theirs"));
    assert_eq!(base_pairs(&app, &path), Some(live_pairs(&app)));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn closing_the_tab_drops_its_base_and_a_rename_moves_it() {
    let _guard = lock();
    let (mut app, path, dir) = app_on_frames("base-close", &FRAMES);
    let renamed = dir.join("renamed.op");
    app.disk_baselines.rename(&path, &renamed);
    assert_eq!(app.disk_baselines.bases.len(), 1);
    app.disk_baselines.sweep(&[]);
    assert_eq!(app.disk_baselines.bases.len(), 0, "no tab holds the file");
    let _ = std::fs::remove_dir_all(dir);
}

/// parse(save(doc)) == doc for what the writer writes: a base taken from a
/// written document must equal what the loader makes of the file, or a merge
/// would take a phantom change from THEIRS.
#[test]
fn what_the_writer_wrote_parses_back_to_the_same_document() {
    let _guard = lock();
    let dir = temp_dir("base-roundtrip");
    let path = dir.join("doc.op");
    let mut state = EditorState::starter();
    state.doc.name = Some("round trip".to_string());
    state.doc.motion = Some(jian_ops_schema::motion::MotionPreference::Reduced);
    state.mark_document_changed();
    save_to_path(&state, &path).unwrap();
    let written = op_editor_core::SharedDoc::capture(&state.doc, None);
    let reloaded =
        op_host_services::doc_io::load_editor_state(&path, op_editor_core::Locale::EnUs).unwrap();
    assert_eq!(
        written,
        op_editor_core::SharedDoc::capture(&reloaded.doc, None),
        "the written document and the parse of its file must be the same document"
    );
    let _ = std::fs::remove_dir_all(dir);
}
