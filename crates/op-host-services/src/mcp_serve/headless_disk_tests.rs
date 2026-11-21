//! The headless server must never replace a file somebody else changed since
//! it last read or wrote it, and must give the agent a way forward.

use super::super::tool_profile::McpAccessProfile;
use super::super::{process_message, tool_text};
use super::*;
use op_editor_core::EditorState;

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "openpencil-headless-disk-{tag}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch dir");
    dir
}

/// A document file with `pages` pages, opened the way the server opens it.
fn serve(dir: &Path, pages: usize) -> (PathBuf, EditorState) {
    let file = dir.join("served.op");
    write_document(&file, pages);
    let state = open_guarded(&file).expect("opens");
    (file, state)
}

fn write_document(file: &Path, pages: usize) {
    let mut state = EditorState::starter();
    for _ in 1..pages {
        state.add_page();
    }
    crate::doc_io::save_to_path(&state, file).expect("writes the fixture");
}

fn call(state: &mut EditorState, file: &Path, tool: &str, arguments: &str) -> String {
    let line = format!(
        r#"{{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{{"name":"{tool}","arguments":{arguments}}}}}"#
    );
    process_message(state, file, &line)
        .expect("dispatch")
        .expect("response")
}

fn add_page(state: &mut EditorState, file: &Path, name: &str) -> String {
    call(state, file, "add_page", &format!(r#"{{"name":"{name}"}}"#))
}

fn is_error(response: &str) -> bool {
    response.contains(r#""isError":true"#)
}

fn pages_on_disk(file: &Path) -> usize {
    crate::doc_io::load_editor_state(file, op_editor_core::Locale::EnUs)
        .expect("loads")
        .page_count()
}

/// A GUI-style rewrite: different content, new inode, later mtime.
fn external_rewrite(file: &Path, pages: usize) {
    std::thread::sleep(std::time::Duration::from_millis(20));
    let staged = file.with_extension("incoming");
    write_document(&staged, pages);
    std::fs::rename(&staged, file).unwrap();
}

#[test]
fn a_write_after_an_external_rewrite_is_refused_and_the_disk_stays_untouched() {
    let dir = scratch("refused");
    let (file, mut state) = serve(&dir, 1);
    assert!(!is_error(&add_page(&mut state, &file, "One")));
    assert_eq!(pages_on_disk(&file), 2);

    external_rewrite(&file, 5);
    let theirs = std::fs::read(&file).unwrap();

    let response = add_page(&mut state, &file, "Two");

    assert!(is_error(&response), "{response}");
    let text = tool_text(&response);
    assert!(text.starts_with("Error: [ChangedOnDisk] "), "{text}");
    assert!(text.contains("served.op changed on disk at "), "{text}");
    assert!(
        text.contains("ago)") || text.contains("just now)"),
        "{text}"
    );
    assert!(text.contains("nothing was saved"), "{text}");
    assert!(text.contains("open_document"), "{text}");
    assert_eq!(std::fs::read(&file).unwrap(), theirs, "their bytes survive");
    assert_eq!(state.page_count(), 3, "the change stays in memory");
}

#[test]
fn every_later_write_stays_refused_until_the_agent_reloads() {
    let dir = scratch("sticky");
    let (file, mut state) = serve(&dir, 1);
    external_rewrite(&file, 5);
    let theirs = std::fs::read(&file).unwrap();
    for name in ["A", "B", "C"] {
        assert!(is_error(&add_page(&mut state, &file, name)));
    }
    assert_eq!(std::fs::read(&file).unwrap(), theirs);
}

#[test]
fn an_identical_rewrite_is_not_a_conflict() {
    let dir = scratch("identical");
    let (file, mut state) = serve(&dir, 1);
    assert!(!is_error(&add_page(&mut state, &file, "One")));
    // What `git checkout` of the same content does: a new file, the same bytes.
    std::thread::sleep(std::time::Duration::from_millis(20));
    let bytes = std::fs::read(&file).unwrap();
    std::fs::remove_file(&file).unwrap();
    std::fs::write(&file, bytes).unwrap();

    let response = add_page(&mut state, &file, "Two");

    assert!(!is_error(&response), "{response}");
    assert_eq!(pages_on_disk(&file), 3);
}

#[test]
fn a_burst_of_writes_all_land() {
    let dir = scratch("burst");
    let (file, mut state) = serve(&dir, 1);
    for index in 0..8 {
        let response = add_page(&mut state, &file, &format!("Page {index}"));
        assert!(!is_error(&response), "write {index}: {response}");
    }
    assert_eq!(pages_on_disk(&file), 9);
}

#[test]
fn open_document_reloads_the_disk_version_and_the_next_write_lands_on_it() {
    let dir = scratch("reload");
    let (file, mut state) = serve(&dir, 1);
    external_rewrite(&file, 5);
    assert!(is_error(&add_page(&mut state, &file, "Lost")));
    assert_eq!(state.page_count(), 2);

    let opened = call(&mut state, &file, "open_document", "{}");

    assert!(!is_error(&opened), "{opened}");
    assert_eq!(state.page_count(), 5, "the disk version replaced memory");
    let response = add_page(&mut state, &file, "After");
    assert!(!is_error(&response), "{response}");
    assert_eq!(pages_on_disk(&file), 6, "their five pages plus ours");
}

#[test]
fn open_document_naming_the_served_file_reloads_it_too() {
    let dir = scratch("reload-path");
    let (file, mut state) = serve(&dir, 1);
    external_rewrite(&file, 4);
    let arguments = serde_json::json!({"filePath": file.to_string_lossy()}).to_string();
    let opened = call(&mut state, &file, "open_document", &arguments);
    assert!(!is_error(&opened), "{opened}");
    assert_eq!(state.page_count(), 4);
}

#[test]
fn open_document_does_not_reload_a_file_that_did_not_change() {
    let dir = scratch("no-reload");
    let (file, mut state) = serve(&dir, 1);
    assert!(!is_error(&add_page(&mut state, &file, "One")));
    let revision = state.document_revision();
    let opened = call(&mut state, &file, "open_document", "{}");
    assert!(!is_error(&opened), "{opened}");
    assert_eq!(state.document_revision(), revision, "memory is kept");
}

#[test]
fn a_save_as_copy_is_never_refused_and_keeps_the_agents_change() {
    let dir = scratch("copy");
    let (file, mut state) = serve(&dir, 1);
    external_rewrite(&file, 5);
    let theirs = std::fs::read(&file).unwrap();
    assert!(is_error(&add_page(&mut state, &file, "Mine")));
    let copy = dir.join("mine-copy.op");
    let arguments = serde_json::json!({"filePath": copy.to_string_lossy()}).to_string();

    let saved = call(&mut state, &file, "save_document", &arguments);

    assert!(!is_error(&saved), "{saved}");
    assert_eq!(
        pages_on_disk(&copy),
        2,
        "the copy holds the in-memory change"
    );
    assert_eq!(
        std::fs::read(&file).unwrap(),
        theirs,
        "the original is untouched"
    );
}

#[test]
fn an_in_place_save_document_is_refused_with_the_typed_error() {
    let dir = scratch("save-in-place");
    let (file, mut state) = serve(&dir, 1);
    external_rewrite(&file, 5);
    let theirs = std::fs::read(&file).unwrap();

    let saved = call(&mut state, &file, "save_document", "{}");

    assert!(is_error(&saved), "{saved}");
    assert!(
        tool_text(&saved).starts_with("Error: [ChangedOnDisk] "),
        "{saved}"
    );
    assert_eq!(std::fs::read(&file).unwrap(), theirs);
}

#[test]
fn a_file_that_is_gone_is_recreated_not_refused() {
    let dir = scratch("missing");
    let (file, mut state) = serve(&dir, 1);
    std::fs::remove_file(&file).unwrap();
    let response = add_page(&mut state, &file, "One");
    assert!(!is_error(&response), "{response}");
    assert_eq!(pages_on_disk(&file), 2);
}

#[test]
fn a_file_that_changed_while_it_was_being_read_is_refused_until_reloaded() {
    let dir = scratch("stale-start");
    let file = dir.join("served.op");
    write_document(&file, 1);
    // The record `open_guarded` makes when the file moved under the load.
    record(&file, DiskBaseline::stale());
    let mut state = open_file(&file).expect("opens").state;
    assert!(is_error(&add_page(&mut state, &file, "One")));
    let opened = call(&mut state, &file, "open_document", "{}");
    assert!(!is_error(&opened), "{opened}");
    assert!(!is_error(&add_page(&mut state, &file, "Two")));
}

#[test]
fn the_lean_catalog_names_the_recovery_that_works_there() {
    let changed = ChangedOnDisk {
        path: PathBuf::from("/work/served.op"),
        changed_at: None,
        now: SystemTime::now(),
    };
    let lean = refusal_response(op_mcp::RequestId::Num(1), &changed, McpAccessProfile::LEAN);
    let full = refusal_response(
        op_mcp::RequestId::Num(1),
        &changed,
        McpAccessProfile::UNRESTRICTED,
    );
    let (lean, full) = (tool_text(&lean), tool_text(&full));
    assert!(lean.starts_with("Error: [ChangedOnDisk] /work/served.op changed on disk;"));
    assert!(
        lean.contains("no open_document") && lean.contains("restart"),
        "{lean}"
    );
    assert!(full.contains("then call open_document to reload"), "{full}");
    assert!(
        full.contains("first call save_document with a new filePath"),
        "{full}"
    );
}

#[test]
fn the_previous_version_is_still_kept_before_a_headless_write() {
    crate::doc_io::version_backup::enable_version_history();
    let dir = scratch("backup");
    let (file, mut state) = serve(&dir, 1);
    let before = std::fs::read(&file).unwrap();
    assert!(!is_error(&add_page(&mut state, &file, "One")));
    let Some(versions) = crate::doc_io::version_backup::versions_dir_for_document(&file) else {
        return; // no settings directory on this machine: backups are off
    };
    let kept: Vec<Vec<u8>> = std::fs::read_dir(&versions)
        .map(|entries| {
            entries
                .flatten()
                .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "op"))
                .map(|entry| std::fs::read(entry.path()).unwrap())
                .collect()
        })
        .unwrap_or_default();
    let _ = std::fs::remove_dir_all(&versions);
    assert!(kept.contains(&before), "the pre-write bytes were kept");
}

#[test]
fn a_refused_idle_finalize_at_shutdown_does_not_replace_the_file_either() {
    let dir = scratch("finalize");
    let (file, mut state) = serve(&dir, 1);
    let mut auto_finalize =
        super::super::auto_finalize::AutoFinalize::for_test(std::time::Duration::ZERO);
    assert!(!is_error(&add_page(&mut state, &file, "One")));
    auto_finalize.note_write(std::time::Instant::now());
    external_rewrite(&file, 5);
    let theirs = std::fs::read(&file).unwrap();
    let mut input = std::io::Cursor::new(Vec::<u8>::new());
    let mut output = Vec::new();
    super::super::auto_finalize::run_stdio_session(
        &mut input,
        &mut output,
        &mut state,
        &file,
        &mut auto_finalize,
        &std::sync::atomic::AtomicBool::new(false),
        McpAccessProfile::UNRESTRICTED,
    )
    .expect("the server shuts down cleanly");
    assert_eq!(std::fs::read(&file).unwrap(), theirs);
}
