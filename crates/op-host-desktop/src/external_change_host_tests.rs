//! A file an open tab is bound to changes on disk behind the editor: the check
//! runs on window focus, on a tab switch and on the dock tick, and acts by the
//! tab's state. Nested in `document_runs_tests` for its fixtures (open tabs, a
//! fake live run). Real files in a temp dir; no window, no dialogs.

use super::*;
use crate::save_session::conflict::OverwritingConflictUi;
use op_host_services::disk_fingerprint::{DiskBaseline, DiskFingerprint};

fn lock() -> std::sync::MutexGuard<'static, ()> {
    agent_indicators::test_guard()
}

fn toast_key(app: &DesktopApp) -> Option<String> {
    app.host
        .editor_state()
        .editor_ui
        .editor_toast
        .as_ref()
        .map(|toast| toast.i18n_key.clone())
}

/// Somebody else saves a valid document named `name` over `path`.
fn rewrite_as(path: &Path, name: &str) {
    std::thread::sleep(std::time::Duration::from_millis(25));
    let mut theirs = EditorState::starter();
    theirs.doc.name = Some(name.to_string());
    save_to_path(&theirs, path).unwrap();
}

/// What `git checkout` does to an unchanged file: the same bytes, a new inode.
fn rename_over_with_same_bytes(path: &Path) {
    let replacement = path.with_extension("op.tmp");
    std::fs::copy(path, &replacement).unwrap();
    std::fs::rename(&replacement, path).unwrap();
    crate::test_rewrite::make_rewrite_visible(path);
}

/// One frame of the check, asked for explicitly.
fn check_all(app: &mut DesktopApp) -> bool {
    app.request_external_check();
    app.pump_external_changes()
}

fn on_screen_name(app: &DesktopApp) -> Option<String> {
    app.host.editor_state().doc.name.clone()
}

fn parked_name(app: &DesktopApp, index: usize) -> Option<String> {
    app.documents
        .parked_document(index)
        .expect("parked")
        .scope()
        .doc()
        .name
        .clone()
}

fn marked(app: &DesktopApp, path: &Path) -> bool {
    app.disk_baselines.external.is_marked(path)
}

#[test]
fn an_unchanged_or_only_touched_file_is_left_alone() {
    let _guard = lock();
    let (mut app, paths, dir) = app_with_documents("ext-touch", &["a.op"]);
    let epoch = app.host.document_epoch();
    assert!(!check_all(&mut app));
    assert!(toast_key(&app).is_none());

    // Same bytes, new inode: git touched it.
    let before = app.disk_baselines.get(&paths[0]).unwrap().fingerprint;
    rename_over_with_same_bytes(&paths[0]);
    assert_ne!(DiskFingerprint::capture(&paths[0]).unwrap(), before);
    assert!(!check_all(&mut app));
    assert_eq!(app.host.document_epoch(), epoch, "not reloaded");
    assert!(!marked(&app, &paths[0]));
    assert!(toast_key(&app).is_none());
    assert_eq!(
        app.disk_baselines.get(&paths[0]).unwrap().fingerprint,
        DiskFingerprint::capture(&paths[0]).unwrap(),
        "the record followed the touch silently"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_changed_file_under_a_clean_tab_reloads_and_keeps_the_view() {
    let _guard = lock();
    let (mut app, paths, dir) = app_with_documents("ext-clean", &["a.op"]);
    let node = {
        use op_editor_core::PenNodeExt;
        let state = app.host.editor_state_mut();
        let id = state.active_children()[0].id_str().to_string();
        state.selection = op_editor_core::SelectionState {
            anchor: op_editor_core::NodeId::new(&id),
            set: vec![op_editor_core::NodeId::new(&id)],
        };
        state.viewport.pan_x = 321.0;
        state.viewport.zoom = 1.75;
        id
    };
    let epoch = app.host.document_epoch();

    rewrite_as(&paths[0], "theirs");
    assert!(check_all(&mut app));

    assert_eq!(on_screen_name(&app).as_deref(), Some("theirs"));
    assert!(!app.document_is_dirty());
    assert_ne!(app.host.document_epoch(), epoch, "async work is dropped");
    let state = app.host.editor_state();
    assert_eq!(state.viewport.pan_x, 321.0, "viewport kept");
    assert_eq!(state.viewport.zoom, 1.75);
    assert_eq!(
        state.selection.set,
        vec![op_editor_core::NodeId::new(&node)],
        "the selected node still exists, so it stays selected"
    );
    assert_eq!(toast_key(&app).as_deref(), Some("dialog.reloadedFromDisk"));
    assert!(!marked(&app, &paths[0]));
    // The record is what was read: the next check is quiet, the next save silent.
    assert!(!check_all(&mut app));
    let mut ui = OverwritingConflictUi::default();
    edit_name(&mut app, "after");
    assert!(app.request_background_save_with(&mut ui));
    assert!(app.finish_background_saves());
    assert_eq!(ui.asked, 0);
    let _ = std::fs::remove_dir_all(dir);
}

fn edit_name(app: &mut DesktopApp, name: &str) {
    let state = app.host.editor_state_mut();
    state.doc.name = Some(name.to_string());
    state.mark_document_changed();
}

#[test]
fn a_parked_clean_tab_is_reloaded_without_showing_it() {
    let _guard = lock();
    let (mut app, paths, dir) = app_with_documents("ext-parked", &["a.op", "b.op"]);
    // b.op is on screen; a.op is parked.
    assert_eq!(app.documents.active_index(), 1);
    edit_name(&mut app, "b-mine");
    rewrite_as(&paths[0], "a-theirs");

    assert!(check_all(&mut app));

    assert_eq!(parked_name(&app, 0).as_deref(), Some("a-theirs"));
    assert_eq!(
        on_screen_name(&app).as_deref(),
        Some("b-mine"),
        "the tab on screen is untouched"
    );
    assert!(app.document_is_dirty());
    assert_eq!(app.documents.active_index(), 1, "no tab switch");
    assert!(!marked(&app, &paths[0]));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_tab_with_unsaved_edits_is_never_reloaded_only_marked_and_the_next_save_asks() {
    let _guard = lock();
    let (mut app, paths, dir) = app_with_documents("ext-dirty", &["a.op"]);
    // The automatic merge has its own tests; this one pins the old behaviour.
    app.host
        .editor_state_mut()
        .editor_ui
        .agent_settings
        .auto_merge_external_changes = false;
    edit_name(&mut app, "mine");
    rewrite_as(&paths[0], "theirs");

    assert!(check_all(&mut app), "the mark needs a repaint");

    assert_eq!(
        on_screen_name(&app).as_deref(),
        Some("mine"),
        "my edits are still there"
    );
    assert!(app.document_is_dirty());
    assert!(marked(&app, &paths[0]));
    assert!(
        toast_key(&app).is_none(),
        "no silent reload, no reload toast"
    );
    // The dock row and the info bar say so.
    app.publish_projects();
    let ui = &app.host.editor_state().editor_ui;
    assert!(ui
        .projects_panel
        .projects
        .iter()
        .flat_map(|project| &project.files)
        .any(|file| file.changed_on_disk));
    assert_eq!(
        op_editor_core::ActiveFileInfo::from_ui(ui, "").save,
        op_editor_core::SaveState::ChangedOnDisk
    );
    // The record stays stale: the next Save asks.
    let mut ui = OverwritingConflictUi::default();
    assert!(app.request_background_save_with(&mut ui));
    assert_eq!(ui.asked, 1);
    assert!(app.finish_background_saves());
    assert!(!marked(&app, &paths[0]), "saving over it clears the mark");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_clean_tab_with_a_live_run_is_left_alone_and_marked() {
    let _guard = lock();
    let (mut app, paths, dir) = app_with_documents("ext-live", &["a.op"]);
    let _run = start_run(&mut app);
    assert!(app.runs.is_live());
    rewrite_as(&paths[0], "theirs");

    check_all(&mut app);

    assert_ne!(
        on_screen_name(&app).as_deref(),
        Some("theirs"),
        "the run's document is not replaced"
    );
    assert!(marked(&app, &paths[0]));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_deleted_file_changes_nothing_here() {
    let _guard = lock();
    let (mut app, paths, dir) = app_with_documents("ext-deleted", &["a.op"]);
    std::fs::remove_file(&paths[0]).unwrap();
    assert!(!check_all(&mut app));
    assert!(
        !marked(&app, &paths[0]),
        "the dock's own 'not on disk' row handles it"
    );
    assert!(app.documents.active_index() == 0);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_record_that_vouches_for_nothing_is_not_marked() {
    let _guard = lock();
    let (mut app, paths, dir) = app_with_documents("ext-stale", &["a.op"]);
    app.disk_baselines.mark_stale(&paths[0]);
    rewrite_as(&paths[0], "theirs");
    check_all(&mut app);
    assert!(!marked(&app, &paths[0]));
    assert_ne!(on_screen_name(&app).as_deref(), Some("theirs"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn regaining_window_focus_runs_the_check() {
    let _guard = lock();
    let (mut app, paths, dir) = app_with_documents("ext-focus", &["a.op"]);
    // Nothing else asks for a check: the dock tick is already accounted for.
    let serial = app.dock_scan_serial();
    app.disk_baselines.external.scan_advanced(serial);
    while app.disk_baselines.external.next().is_some() {}
    rewrite_as(&paths[0], "theirs");
    assert!(!app.pump_external_changes(), "nothing is due yet");
    assert_ne!(on_screen_name(&app).as_deref(), Some("theirs"));
    app.on_window_focus_changed(false);
    app.on_window_focus_changed(true);
    assert!(app.pump_external_changes());
    assert_eq!(on_screen_name(&app).as_deref(), Some("theirs"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn switching_to_a_tab_checks_its_file_first() {
    let _guard = lock();
    let (mut app, paths, dir) = app_with_documents("ext-switch", &["a.op", "b.op"]);
    rewrite_as(&paths[0], "a-theirs");
    // Drain the queue of any earlier request: only the switch asks now.
    while app.disk_baselines.external.next().is_some() {}
    assert!(app.activate_document_slot(0));
    assert!(app.pump_external_changes());
    assert_eq!(on_screen_name(&app).as_deref(), Some("a-theirs"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn an_unfocused_window_does_no_checking() {
    let _guard = lock();
    let (mut app, paths, dir) = app_with_documents("ext-unfocused", &["a.op"]);
    app.on_window_focus_changed(false);
    rewrite_as(&paths[0], "theirs");
    app.request_external_check();
    assert!(!app.pump_external_changes());
    assert_ne!(on_screen_name(&app).as_deref(), Some("theirs"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn at_most_one_changed_file_is_judged_per_frame() {
    let _guard = lock();
    let (mut app, paths, dir) = app_with_documents("ext-bounded", &["a.op", "b.op", "c.op"]);
    // c.op is on screen. Change the two parked files.
    rewrite_as(&paths[0], "a-theirs");
    rewrite_as(&paths[1], "b-theirs");
    app.request_external_check();
    assert!(app.pump_external_changes());
    let reloaded_first_frame = [0, 1]
        .iter()
        .filter(|index| parked_name(&app, **index).is_some_and(|name| name.ends_with("-theirs")))
        .count();
    assert_eq!(reloaded_first_frame, 1, "bounded work per frame");
    assert!(
        app.pump_external_changes(),
        "the next frame takes the other"
    );
    assert_eq!(parked_name(&app, 0).as_deref(), Some("a-theirs"));
    assert_eq!(parked_name(&app, 1).as_deref(), Some("b-theirs"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_judged_changed_file_is_not_read_again_on_every_tick() {
    let _guard = lock();
    let (mut app, paths, dir) = app_with_documents("ext-memo", &["a.op"]);
    app.host
        .editor_state_mut()
        .editor_ui
        .agent_settings
        .auto_merge_external_changes = false;
    edit_name(&mut app, "mine");
    rewrite_as(&paths[0], "theirs");
    assert!(check_all(&mut app));
    let current = DiskFingerprint::capture(&paths[0]).unwrap();
    assert!(app
        .disk_baselines
        .external
        .is_known_changed(&paths[0], current));
    // A later tick finds the same state: nothing new to paint.
    assert!(!check_all(&mut app));
    assert!(marked(&app, &paths[0]));
    // The baseline itself was never replaced by the check.
    assert!(!matches!(
        app.disk_baselines.get(&paths[0]),
        Some(DiskBaseline { fingerprint, .. }) if fingerprint == current
    ));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_file_that_cannot_be_loaded_is_marked_once_and_not_parsed_again() {
    let _guard = lock();
    let (mut app, paths, dir) = app_with_documents("ext-broken", &["a.op"]);
    // A merge conflict leaves markers in the file: it is no longer valid JSON.
    std::thread::sleep(std::time::Duration::from_millis(25));
    std::fs::write(
        &paths[0],
        b"<<<<<<< HEAD\n{\"a\":1}\n=======\n{\"a\":2}\n>>>>>>> feature\n",
    )
    .unwrap();
    let epoch = app.host.document_epoch();

    assert!(check_all(&mut app), "the mark needs a repaint");
    assert_eq!(app.disk_baselines.external.reload_attempts(), 1);
    assert!(marked(&app, &paths[0]));
    assert_eq!(
        app.host.document_epoch(),
        epoch,
        "the document is untouched"
    );
    assert!(!app.document_is_dirty());
    assert!(
        toast_key(&app).is_none(),
        "no 'reloaded' toast for a failure"
    );

    // Focus, tab switch and dock ticks look again: the same broken file is not
    // parsed again.
    for _ in 0..3 {
        check_all(&mut app);
    }
    assert_eq!(app.disk_baselines.external.reload_attempts(), 1);
    assert!(marked(&app, &paths[0]));

    // Once the file is valid again (a new state), it reloads.
    rewrite_as(&paths[0], "resolved");
    assert!(check_all(&mut app));
    assert_eq!(app.disk_baselines.external.reload_attempts(), 2);
    assert_eq!(on_screen_name(&app).as_deref(), Some("resolved"));
    assert!(!marked(&app, &paths[0]));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_property_field_being_typed_in_defers_the_reload_of_a_clean_tab() {
    let _guard = lock();
    let (mut app, paths, dir) = app_with_documents("ext-typing", &["a.op"]);
    app.host.editor_state_mut().ui.property_focus = Some(op_editor_core::PropertyFocus::PositionX);
    rewrite_as(&paths[0], "theirs");
    check_all(&mut app);
    assert_ne!(
        on_screen_name(&app).as_deref(),
        Some("theirs"),
        "the draft is not dropped"
    );
    app.host.editor_state_mut().ui.property_focus = None;
    app.disk_baselines.external.requeue_deferred();
    assert!(check_all(&mut app));
    assert_eq!(on_screen_name(&app).as_deref(), Some("theirs"));
    let _ = std::fs::remove_dir_all(dir);
}
