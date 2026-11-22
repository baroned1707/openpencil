//! An unsaved tab whose file changed on disk: merged when it can be, marked and
//! asked about when it cannot. Real files in a temp dir, the real per-frame
//! check, no window and no dialogs. Nested in `document_runs_tests`.

use super::auto_merge_fixtures::*;
use super::*;
use crate::disk_baseline_host::auto_merge::MergeDecline;
use crate::disk_baseline_host::external_change::TabFacts;
use crate::save_session::conflict::OverwritingConflictUi;
use op_host_services::disk_fingerprint::{DiskBaseline, DiskFingerprint};
use op_host_services::doc_io::CanonicalSaveSnapshot;

const FRAMES: [(&str, &str); 3] = [("a", "A"), ("b", "B"), ("c", "C")];

/// MINE renames `a` and adds `m1`; THEIRS renames `b`, adds `d` and drops `c`.
fn disjoint_edits(app: &mut DesktopApp, path: &Path) {
    rename_live(app, "a", "A-mine");
    add_live(app, "m1", "Mine new");
    rewrite_settled(path, &[("a", "A"), ("b", "B-theirs"), ("d", "Theirs new")]);
}

fn undo_depth(app: &DesktopApp) -> usize {
    app.host.editor_state().history.past.len()
}

fn arg<'a>(args: &'a [(String, String)], name: &str) -> &'a str {
    args.iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
        .unwrap_or_else(|| panic!("toast has {name}"))
}

#[test]
fn disjoint_edits_are_merged_once_and_the_tab_stays_dirty_and_saves_without_asking() {
    let _guard = lock();
    let (mut app, path, dir) = app_on_frames("merge-once", &FRAMES);
    disjoint_edits(&mut app, &path);
    let epoch = app.host.document_epoch();
    let depth = undo_depth(&app);

    assert!(check_all(&mut app), "the merge needs a repaint");

    let live = live_pairs(&app);
    assert!(
        live.contains(&pair("a", "A-mine")),
        "my edit stays: {live:?}"
    );
    assert!(live.contains(&pair("m1", "Mine new")), "my node stays");
    assert!(live.contains(&pair("b", "B-theirs")), "their edit arrived");
    assert!(
        live.contains(&pair("d", "Theirs new")),
        "their node arrived"
    );
    assert!(
        !live.iter().any(|(id, _)| id == "c"),
        "their delete arrived"
    );
    assert!(app.document_is_dirty(), "the merge is not a save");
    assert!(!marked(&app, &path), "the mark is gone");
    assert_ne!(app.host.document_epoch(), epoch, "MCP agents re-read");
    assert_eq!(undo_depth(&app), depth + 1, "ONE undo step");
    let (key, args) = toast_args(&app).expect("the user is told");
    assert_eq!(key, "dialog.mergedFromDisk");
    assert_eq!(arg(&args, "added"), "1");
    assert_eq!(arg(&args, "conflicts"), "0");
    assert!(arg(&args, "updated").parse::<usize>().unwrap() >= 1);

    // The next tick finds the record equal to the disk: not merged again.
    let epoch_after = app.host.document_epoch();
    assert!(!check_all(&mut app));
    assert_eq!(app.host.document_epoch(), epoch_after);
    assert_eq!(undo_depth(&app), depth + 1);

    // The base is THEIRS now, and the next Save writes the merged document
    // with no conflict prompt.
    app.sweep_disk_baselines();
    let mut ui = OverwritingConflictUi::default();
    assert!(app.request_background_save_with(&mut ui));
    assert!(app.finish_background_saves());
    assert_eq!(
        ui.asked, 0,
        "no prompt: the disk is what the editor vouches for"
    );
    assert_eq!(file_pairs(&path).len(), live.len());
    assert!(file_pairs(&path).contains(&pair("b", "B-theirs")));
    assert!(file_pairs(&path).contains(&pair("a", "A-mine")));
    assert!(!app.document_is_dirty());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_same_property_conflict_keeps_my_version_and_is_counted() {
    let _guard = lock();
    let (mut app, path, dir) = app_on_frames("merge-conflict", &FRAMES);
    rename_live(&mut app, "a", "A-mine");
    rewrite_settled(&path, &[("a", "A-theirs"), ("b", "B"), ("c", "C")]);

    assert!(check_all(&mut app));

    assert!(live_pairs(&app).contains(&pair("a", "A-mine")), "MINE wins");
    let (key, args) = toast_args(&app).expect("a conflict is worth telling");
    assert_eq!(key, "dialog.mergedFromDisk");
    assert_eq!(arg(&args, "conflicts"), "1");
    assert!(app.document_is_dirty());
    assert!(!marked(&app, &path));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn deleting_a_node_i_changed_keeps_it() {
    let _guard = lock();
    let (mut app, path, dir) = app_on_frames("merge-delete-modify", &FRAMES);
    rename_live(&mut app, "c", "C-mine");
    rewrite_settled(&path, &[("a", "A"), ("b", "B")]);

    assert!(check_all(&mut app));

    assert!(live_pairs(&app).contains(&pair("c", "C-mine")));
    let (_, args) = toast_args(&app).unwrap();
    assert_eq!(arg(&args, "conflicts"), "1");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_unsaved_version_is_kept_byte_for_byte_before_it_is_replaced() {
    let _guard = lock();
    let (mut app, path, dir) = app_on_frames("merge-backup", &FRAMES);
    disjoint_edits(&mut app, &path);
    // What a save of MINE right now would write.
    let mine_snapshot = CanonicalSaveSnapshot::capture(app.host.editor_state());
    let reference = dir.join("mine-reference.op");
    op_host_services::doc_io::save_snapshot_to_path_hashed(&mine_snapshot, &reference).unwrap();

    assert!(check_all(&mut app));

    let folder = op_host_services::doc_io::version_backup::versions_dir_for_document(&path)
        .expect("a settings dir")
        .join("premerge");
    let mut backups: Vec<_> = std::fs::read_dir(&folder)
        .expect("the premerge folder exists")
        .flatten()
        .map(|entry| entry.path())
        .collect();
    backups.sort();
    let newest = backups.pop().expect("a backup was written");
    assert_eq!(
        std::fs::read(&newest).unwrap(),
        std::fs::read(&reference).unwrap(),
        "the backup holds exactly MINE's bytes"
    );
    let _ = std::fs::remove_dir_all(dir);
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn a_change_to_a_top_level_field_alone_is_merged_as_one_step() {
    let _guard = lock();
    let (mut app, path, dir) = app_on_frames("merge-noop", &FRAMES);
    rename_live(&mut app, "a", "A-mine");
    // The file changed only in a top-level field (the document's name).
    let mut theirs = frames_document(&FRAMES);
    theirs.name = Some("renamed elsewhere".to_string());
    std::thread::sleep(std::time::Duration::from_millis(25));
    save_to_path(&EditorState::from_document(theirs), &path).unwrap();
    settle(&path);
    let depth = undo_depth(&app);

    assert!(check_all(&mut app));

    assert!(!marked(&app, &path));
    assert!(app.document_is_dirty());
    assert_eq!(
        app.host.editor_state().doc.name.as_deref(),
        Some("renamed elsewhere"),
        "the document name is a three-way field: theirs changed, mine did not"
    );
    assert!(undo_depth(&app) > depth, "that is a change, so a step");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_file_whose_bytes_changed_but_not_its_document_is_adopted_without_a_step() {
    let _guard = lock();
    let (mut app, path, dir) = app_on_frames("merge-noop", &FRAMES);
    rename_live(&mut app, "a", "A-mine");
    // Same document, different bytes (a trailing newline): the hash differs.
    std::thread::sleep(std::time::Duration::from_millis(25));
    let mut bytes = std::fs::read(&path).unwrap();
    bytes.push(b'\n');
    std::fs::write(&path, bytes).unwrap();
    settle(&path);
    let depth = undo_depth(&app);
    let epoch = app.host.document_epoch();

    assert!(check_all(&mut app));

    assert_eq!(undo_depth(&app), depth, "nothing to undo");
    assert_eq!(
        app.host.document_epoch(),
        epoch,
        "the document was not replaced"
    );
    assert!(toast_args(&app).is_none(), "nothing to tell");
    assert!(!marked(&app, &path));
    assert!(app.document_is_dirty());
    let mut ui = OverwritingConflictUi::default();
    assert!(app.request_background_save_with(&mut ui));
    assert_eq!(ui.asked, 0, "the file is vouched for again");
    assert!(app.finish_background_saves());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn undoing_the_merge_makes_the_next_save_ask_because_the_disk_holds_theirs() {
    let _guard = lock();
    let (mut app, path, dir) = app_on_frames("merge-undo", &FRAMES);
    disjoint_edits(&mut app, &path);
    assert!(check_all(&mut app));
    assert!(app.disk_baselines.get(&path).unwrap().is_known());

    // Cmd+Z takes the merge back: the tab shows MINE-before-merge again.
    assert!(app.host.editor_state_mut().undo());
    assert!(!live_pairs(&app).contains(&pair("b", "B-theirs")));
    app.sweep_disk_baselines();

    assert!(
        !app.disk_baselines.get(&path).unwrap().is_known(),
        "the record no longer vouches for the file"
    );
    let mut ui = OverwritingConflictUi::default();
    assert!(app.request_background_save_with(&mut ui));
    assert_eq!(
        ui.asked, 1,
        "saving would have buried their changes silently"
    );
    assert!(app.finish_background_saves());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn an_undo_followed_at_once_by_a_save_is_caught_without_a_frame_in_between() {
    let _guard = lock();
    let (mut app, path, dir) = app_on_frames("merge-undo-save", &FRAMES);
    disjoint_edits(&mut app, &path);
    assert!(check_all(&mut app));
    assert!(app.host.editor_state_mut().undo());
    // No sweep, no frame: the Save itself must notice.
    let mut ui = OverwritingConflictUi::default();
    assert!(app.request_background_save_with(&mut ui));
    assert_eq!(ui.asked, 1);
    assert!(app.finish_background_saves());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn an_undo_of_an_ordinary_edit_after_the_merge_does_not_distrust_the_file() {
    let _guard = lock();
    let (mut app, path, dir) = app_on_frames("merge-undo-other", &FRAMES);
    disjoint_edits(&mut app, &path);
    assert!(check_all(&mut app));
    app.host.editor_state_mut().commit_history();
    rename_live(&mut app, "b", "B-after");
    assert!(app.host.editor_state_mut().undo());
    app.sweep_disk_baselines();
    assert!(app.disk_baselines.get(&path).unwrap().is_known());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn with_the_setting_off_the_tab_is_only_marked_and_the_save_asks() {
    let _guard = lock();
    let (mut app, path, dir) = app_on_frames("merge-off", &FRAMES);
    disable_auto_merge(&mut app);
    disjoint_edits(&mut app, &path);
    let epoch = app.host.document_epoch();

    assert!(check_all(&mut app));

    assert_eq!(
        app.host.document_epoch(),
        epoch,
        "the document is untouched"
    );
    assert!(marked(&app, &path));
    assert!(toast_args(&app).is_none());
    assert!(!live_pairs(&app).contains(&pair("b", "B-theirs")));
    let mut ui = OverwritingConflictUi::default();
    assert!(app.request_background_save_with(&mut ui));
    assert_eq!(ui.asked, 1);
    assert!(app.finish_background_saves());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_file_that_cannot_be_parsed_is_never_merged_and_stays_marked() {
    let _guard = lock();
    let (mut app, path, dir) = app_on_frames("merge-conflict-markers", &FRAMES);
    rename_live(&mut app, "a", "A-mine");
    std::thread::sleep(std::time::Duration::from_millis(25));
    std::fs::write(
        &path,
        b"<<<<<<< HEAD\n{\"a\":1}\n=======\n{\"a\":2}\n>>>>>>> feature\n",
    )
    .unwrap();
    settle(&path);
    let epoch = app.host.document_epoch();

    assert!(check_all(&mut app));

    assert_eq!(app.host.document_epoch(), epoch);
    assert!(marked(&app, &path));
    assert!(toast_args(&app).is_none());
    assert!(live_pairs(&app).contains(&pair("a", "A-mine")));
    let current = DiskFingerprint::capture(&path).unwrap();
    assert!(
        app.disk_baselines
            .external
            .merge_declined_at(&path, current),
        "it is not parsed again until it changes"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_merge_the_merger_refuses_falls_back_to_the_mark() {
    let _guard = lock();
    let (mut app, path, dir) = app_on_frames("merge-abort", &FRAMES);
    rename_live(&mut app, "a", "A-mine");
    // A file whose ids repeat: the merger will not combine it.
    rewrite_settled(&path, &[("a", "A"), ("b", "B"), ("b", "B again")]);
    let epoch = app.host.document_epoch();

    assert!(check_all(&mut app));

    assert_eq!(app.host.document_epoch(), epoch, "nothing was changed");
    assert!(marked(&app, &path));
    assert!(live_pairs(&app).contains(&pair("a", "A-mine")));
    assert_eq!(live_pairs(&app).len(), 3);
    let mut ui = OverwritingConflictUi::default();
    assert!(app.request_background_save_with(&mut ui));
    assert_eq!(ui.asked, 1, "today's prompt");
    assert!(app.finish_background_saves());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_tab_without_a_base_falls_back_to_the_mark() {
    let _guard = lock();
    let (mut app, path, dir) = app_on_frames("merge-no-base", &FRAMES);
    app.disk_baselines.bases.forget(&path);
    rename_live(&mut app, "a", "A-mine");
    rewrite_settled(&path, &[("a", "A"), ("b", "B-theirs"), ("c", "C")]);
    app.disk_baselines.bases.forget(&path);
    assert!(check_all(&mut app));
    assert!(marked(&app, &path));
    assert!(!live_pairs(&app).contains(&pair("b", "B-theirs")));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_file_still_being_written_is_merged_by_the_following_frames_with_no_new_request() {
    let _guard = lock();
    let (mut app, path, dir) = app_on_frames("merge-settling", &FRAMES);
    rename_live(&mut app, "a", "A-mine");
    std::thread::sleep(std::time::Duration::from_millis(25));
    write_frames(&path, &[("a", "A"), ("b", "B-theirs"), ("c", "C")]);
    // Written just now: not merged yet, so marked meanwhile.
    check_all(&mut app);
    assert!(marked(&app, &path));
    assert!(!live_pairs(&app).contains(&pair("b", "B-theirs")));
    assert!(
        app.disk_baselines.external.has_pending(),
        "the file is looked at again on a later frame"
    );
    // The file settles; nothing asks for a check (no focus, no tab switch, no
    // dock tick): the frame pump alone merges it.
    settle(&path);
    assert!(app.pump_external_changes());
    assert!(live_pairs(&app).contains(&pair("b", "B-theirs")));
    assert!(!marked(&app, &path));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn deferral_rules_hold_the_merge_back_without_touching_anything() {
    let _guard = lock();
    let (mut app, path, dir) = app_on_frames("merge-defer", &FRAMES);
    rename_live(&mut app, "a", "A-mine");
    rewrite_settled(&path, &[("a", "A"), ("b", "B-theirs"), ("c", "C")]);
    let current = DiskFingerprint::capture(&path).unwrap();
    let dirty = TabFacts {
        dirty: true,
        ..TabFacts::default()
    };
    let now = std::time::SystemTime::now();
    let epoch = app.host.document_epoch();
    let mut attempt = |facts: TabFacts| {
        app.try_auto_merge(0, &path, current, &facts, now)
            .err()
            .map(|decline| std::mem::discriminant(&decline))
    };
    let expect = |decline: MergeDecline| Some(std::mem::discriminant(&decline));

    assert_eq!(
        attempt(TabFacts {
            collaboration_bound: true,
            ..dirty
        }),
        expect(MergeDecline::CollaborationBound)
    );
    assert_eq!(
        attempt(TabFacts {
            save_in_flight: true,
            ..dirty
        }),
        expect(MergeDecline::SaveInFlight)
    );
    assert_eq!(
        attempt(TabFacts {
            busy: true,
            ..dirty
        }),
        expect(MergeDecline::Busy)
    );
    assert_eq!(attempt(TabFacts::default()), expect(MergeDecline::NotDirty));
    assert_eq!(app.host.document_epoch(), epoch);
    assert!(!live_pairs(&app).contains(&pair("b", "B-theirs")));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_property_field_being_typed_in_holds_the_merge_back() {
    let _guard = lock();
    let (mut app, path, dir) = app_on_frames("merge-typing", &FRAMES);
    rename_live(&mut app, "a", "A-mine");
    rewrite_settled(&path, &[("a", "A"), ("b", "B-theirs"), ("c", "C")]);
    app.host.editor_state_mut().ui.property_focus = Some(op_editor_core::PropertyFocus::PositionX);
    check_all(&mut app);
    assert!(
        !live_pairs(&app).contains(&pair("b", "B-theirs")),
        "not while typing"
    );
    assert!(marked(&app, &path), "marked meanwhile");
    app.host.editor_state_mut().ui.property_focus = None;
    assert!(
        app.pump_external_changes(),
        "the next frame, no new request"
    );
    assert!(live_pairs(&app).contains(&pair("b", "B-theirs")));
    assert!(!marked(&app, &path));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_live_agent_run_marks_the_tab_and_the_merge_happens_at_the_run_end_before_the_autosave() {
    let _guard = lock();
    let (mut app, path, dir) = app_on_frames("merge-run", &FRAMES);
    app.pump_document_runs();
    let run = start_run(&mut app);
    let ack = run.insert("Agent frame");
    app.pump_document_runs();
    assert!(!ack.try_recv().expect("ran").is_error);
    rewrite_settled(&path, &[("a", "A"), ("b", "B-theirs"), ("c", "C")]);

    check_all(&mut app);
    assert!(marked(&app, &path), "marked while the run is live");
    assert!(!live_pairs(&app).contains(&pair("b", "B-theirs")));

    run.finish();
    app.pump_document_runs();

    assert!(!app.document_is_dirty(), "the autosave went ahead");
    assert_ne!(
        toast_args(&app).map(|(key, _)| key).as_deref(),
        Some("dialog.autosaveChangedOnDisk"),
        "the autosave was not refused"
    );
    let saved = file_pairs(&path);
    assert!(
        saved.contains(&pair("b", "B-theirs")),
        "their change survived: {saved:?}"
    );
    assert!(
        saved.iter().any(|(_, name)| name == "Agent frame"),
        "the agent's work was saved: {saved:?}"
    );
    assert!(!marked(&app, &path));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn my_node_whose_id_theirs_also_used_gets_a_new_id_and_the_selection_follows_it() {
    let _guard = lock();
    let (mut app, path, dir) = app_on_frames("merge-remap", &FRAMES);
    add_live(&mut app, "n-new", "Mine new");
    select_live(&mut app, &["n-new"]);
    rewrite_settled(
        &path,
        &[("a", "A"), ("b", "B"), ("c", "C"), ("n-new", "Theirs new")],
    );

    assert!(check_all(&mut app));

    let live = live_pairs(&app);
    assert!(
        live.contains(&pair("n-new", "Theirs new")),
        "THEIRS keeps the id"
    );
    let (mine_id, _) = live
        .iter()
        .find(|(_, name)| name == "Mine new")
        .expect("my node survived");
    assert_ne!(mine_id, "n-new", "mine was given a fresh id");
    assert_eq!(
        app.host.editor_state().selection.set,
        vec![op_editor_core::NodeId::new(mine_id)],
        "the selection follows my node"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_view_and_the_surviving_selection_are_kept() {
    let _guard = lock();
    let (mut app, path, dir) = app_on_frames("merge-view", &FRAMES);
    rename_live(&mut app, "a", "A-mine");
    select_live(&mut app, &["a", "c"]);
    app.host.editor_state_mut().viewport.pan_x = 321.0;
    app.host.editor_state_mut().viewport.zoom = 1.75;
    rewrite_settled(&path, &[("a", "A"), ("b", "B-theirs")]);

    assert!(check_all(&mut app));

    let state = app.host.editor_state();
    assert_eq!(state.viewport.pan_x, 321.0);
    assert_eq!(state.viewport.zoom, 1.75);
    // `c` was deleted by theirs and untouched by me: gone, `a` stays.
    assert_eq!(state.selection.set, vec![op_editor_core::NodeId::new("a")]);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_parked_dirty_tab_is_merged_without_showing_it() {
    let _guard = lock();
    let dir = temp_dir("merge-parked");
    let first = dir.join("first.op");
    let second = dir.join("second.op");
    write_frames(&first, &FRAMES);
    write_frames(&second, &[("z", "Z")]);
    let mut app = DesktopApp::new(None);
    assert!(app.open_document_tab(first.clone()));
    assert!(app.open_document_tab(second.clone()));
    app.sweep_disk_baselines();
    // The first tab is parked; edit it through the lens by switching, then back.
    assert!(app.activate_document_slot(0));
    rename_live(&mut app, "a", "A-mine");
    app.sweep_disk_baselines();
    assert!(app.activate_document_slot(1));
    app.sweep_disk_baselines();
    rewrite_settled(&first, &[("a", "A"), ("b", "B-theirs"), ("c", "C")]);
    let epoch = app.host.document_epoch();

    assert!(check_all(&mut app));

    assert_eq!(app.documents.active_index(), 1, "no tab switch");
    assert_eq!(
        app.host.document_epoch(),
        epoch,
        "the document on screen is untouched"
    );
    let merged = root_pairs(
        app.documents
            .parked_document(0)
            .expect("parked")
            .scope()
            .doc(),
    );
    assert!(merged.contains(&pair("a", "A-mine")));
    assert!(merged.contains(&pair("b", "B-theirs")));
    assert!(app.documents.is_dirty(0, false), "still unsaved");
    assert!(!marked(&app, &first));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_clean_tab_is_still_reloaded_plainly_not_merged() {
    let _guard = lock();
    let (mut app, path, dir) = app_on_frames("merge-clean", &FRAMES);
    rewrite_settled(&path, &[("a", "A"), ("b", "B-theirs"), ("c", "C")]);

    assert!(check_all(&mut app));

    assert!(live_pairs(&app).contains(&pair("b", "B-theirs")));
    assert!(!app.document_is_dirty(), "a reload leaves the tab clean");
    assert_eq!(
        toast_args(&app).map(|(key, _)| key).as_deref(),
        Some("dialog.reloadedFromDisk")
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_merge_drops_the_revert_last_agent_run_checkpoint() {
    let _guard = lock();
    let (mut app, path, dir) = app_on_frames("merge-checkpoint", &FRAMES);
    app.runs.checkpoint = Some(crate::run_checkpoint::RunCheckpoint::capture(&app.host));
    disjoint_edits(&mut app, &path);
    assert!(check_all(&mut app));
    app.pump_document_runs();
    assert!(
        app.runs.checkpoint.is_none(),
        "it belongs to a document that is gone"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_new_baseline_is_exactly_the_merged_file_so_a_later_change_is_a_new_merge() {
    let _guard = lock();
    let (mut app, path, dir) = app_on_frames("merge-twice", &FRAMES);
    disjoint_edits(&mut app, &path);
    assert!(check_all(&mut app));
    let baseline: DiskBaseline = app.disk_baselines.get(&path).unwrap();
    assert_eq!(
        baseline.fingerprint,
        DiskFingerprint::capture(&path).unwrap()
    );
    assert!(baseline.content.is_some());
    assert!(
        app.disk_baselines.bases.paired(&path, &baseline).is_some(),
        "the base is THEIRS, paired with the new baseline"
    );

    // Somebody changes the file again: merged again against the new base.
    rewrite_settled(
        &path,
        &[
            ("a", "A"),
            ("b", "B-theirs"),
            ("d", "Theirs new"),
            ("e", "Second"),
        ],
    );
    assert!(check_all(&mut app));
    let live = live_pairs(&app);
    assert!(live.contains(&pair("e", "Second")));
    assert!(
        live.contains(&pair("a", "A-mine")),
        "my first edit is still mine"
    );
    let _ = std::fs::remove_dir_all(dir);
}
