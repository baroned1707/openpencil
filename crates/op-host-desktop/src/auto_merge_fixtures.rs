//! Shared fixtures of the base-snapshot and auto-merge tests: small documents
//! of named frames, edits on the live tab, and a file that "somebody else"
//! rewrote a while ago (so it is not still settling).

use super::*;
use op_editor_core::pen_node_ext::PenNodeExt;
use op_editor_core::{NodeId, SelectionState};
use std::time::{Duration, SystemTime};

pub(super) fn lock() -> std::sync::MutexGuard<'static, ()> {
    agent_indicators::test_guard()
}

/// `{"children":[frame id=name, ...]}` as a loaded document.
pub(super) fn frames_document(frames: &[(&str, &str)]) -> jian_ops_schema::PenDocument {
    let nodes: Vec<String> = frames
        .iter()
        .map(|(id, name)| {
            format!(
                r##"{{"type":"frame","id":"{id}","name":"{name}","x":0,"y":0,"width":400,"height":300,"children":[]}}"##
            )
        })
        .collect();
    let source = format!(
        r##"{{"version":"{}","name":"doc","children":[{}]}}"##,
        env!("CARGO_PKG_VERSION"),
        nodes.join(",")
    );
    jian_ops_schema::load_str(&source)
        .expect("fixture parses")
        .value
}

/// Write `frames` as a real `.op` file.
pub(super) fn write_frames(path: &Path, frames: &[(&str, &str)]) {
    let state = EditorState::from_document(frames_document(frames));
    save_to_path(&state, path).expect("fixture saves");
}

/// Somebody else saves `frames` over `path`, and nobody touches it for a
/// while: its modification time is moved back past the quiet period.
pub(super) fn rewrite_settled(path: &Path, frames: &[(&str, &str)]) {
    std::thread::sleep(Duration::from_millis(25));
    write_frames(path, frames);
    settle(path);
}

pub(super) fn settle(path: &Path) {
    let file = std::fs::OpenOptions::new().write(true).open(path).unwrap();
    file.set_modified(SystemTime::now() - Duration::from_secs(30))
        .unwrap();
}

/// An app with one tab on `path`, after the first frame (the base is taken).
pub(super) fn app_on_frames(tag: &str, frames: &[(&str, &str)]) -> (DesktopApp, PathBuf, PathBuf) {
    let dir = temp_dir(tag);
    let path = dir.join("doc.op");
    write_frames(&path, frames);
    let mut app = DesktopApp::new(None);
    assert!(app.open_document_tab(path.clone()));
    app.sweep_disk_baselines();
    (app, path, dir)
}

pub(super) fn root_pairs(doc: &jian_ops_schema::PenDocument) -> Vec<(String, String)> {
    doc.children
        .iter()
        .map(|node| {
            (
                node.id_str().to_string(),
                node.base().name.clone().unwrap_or_default(),
            )
        })
        .collect()
}

pub(super) fn live_pairs(app: &DesktopApp) -> Vec<(String, String)> {
    root_pairs(&app.host.editor_state().doc)
}

pub(super) fn file_pairs(path: &Path) -> Vec<(String, String)> {
    let loaded =
        op_host_services::doc_io::load_editor_state(path, op_editor_core::Locale::EnUs).unwrap();
    root_pairs(&loaded.doc)
}

pub(super) fn pair(id: &str, name: &str) -> (String, String) {
    (id.to_string(), name.to_string())
}

/// An unsaved edit on the tab on screen: rename the root node `id`.
pub(super) fn rename_live(app: &mut DesktopApp, id: &str, name: &str) {
    let state = app.host.editor_state_mut();
    let node = state
        .doc
        .children
        .iter_mut()
        .find(|node| node.id_str() == id)
        .expect("node exists");
    node.base_mut().name = Some(name.to_string());
    state.mark_document_changed();
}

/// An unsaved edit on the tab on screen: add a root frame.
pub(super) fn add_live(app: &mut DesktopApp, id: &str, name: &str) {
    let node = frames_document(&[(id, name)]).children.remove(0);
    let state = app.host.editor_state_mut();
    state.doc.children.push(node);
    state.mark_document_changed();
}

pub(super) fn select_live(app: &mut DesktopApp, ids: &[&str]) {
    app.host.editor_state_mut().selection = SelectionState {
        anchor: NodeId::new(ids[ids.len() - 1]),
        set: ids.iter().map(|id| NodeId::new(*id)).collect(),
    };
}

pub(super) fn toast_args(app: &DesktopApp) -> Option<(String, Vec<(String, String)>)> {
    app.host
        .editor_state()
        .editor_ui
        .editor_toast
        .as_ref()
        .map(|toast| (toast.i18n_key.clone(), toast.args.clone()))
}

/// One frame of the external-change check, asked for explicitly.
pub(super) fn check_all(app: &mut DesktopApp) -> bool {
    app.request_external_check();
    app.pump_external_changes()
}

pub(super) fn marked(app: &DesktopApp, path: &Path) -> bool {
    app.disk_baselines.external.is_marked(path)
}

pub(super) fn disable_auto_merge(app: &mut DesktopApp) {
    app.host
        .editor_state_mut()
        .editor_ui
        .agent_settings
        .auto_merge_external_changes = false;
}
