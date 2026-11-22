//! Owner-run measurement of the base snapshot and the merge on a real big
//! document. `#[ignore]`d: it needs `OP_MERGE_BENCH_DOC=<path to a .op>` (the
//! file is only COPIED, never written) and prints timings and resident memory.
//!
//!   OP_MERGE_BENCH_DOC=/path/design.op cargo test -p op-host-desktop \
//!     --release auto_merge_bench -- --ignored --nocapture
//!
//! Nested in `document_runs_tests` for its fixtures.

use super::auto_merge_fixtures::*;
use super::*;
use op_editor_core::pen_node_ext::PenNodeExt;
use std::time::Instant;

/// Resident memory of this process now, in MiB (macOS / Linux `ps`).
fn resident_mib() -> f64 {
    let output = std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &std::process::id().to_string()])
        .output()
        .expect("ps runs");
    String::from_utf8_lossy(&output.stdout)
        .trim()
        .parse::<f64>()
        .unwrap_or(0.0)
        / 1024.0
}

fn first_two_root_ids(state: &EditorState) -> (String, String) {
    let mut ids = state
        .doc
        .children
        .iter()
        .map(|node| node.id_str().to_string());
    let pages_ids: Vec<String> = state
        .doc
        .pages
        .iter()
        .flatten()
        .flat_map(|page| page.children.iter().map(|node| node.id_str().to_string()))
        .collect();
    let mut all: Vec<String> = ids.by_ref().collect();
    all.extend(pages_ids);
    assert!(all.len() >= 2, "the document needs two top-level nodes");
    (all[0].clone(), all[1].clone())
}

fn rename_any_root(state: &mut EditorState, id: &str, name: &str) {
    let all_roots = state.doc.children.iter_mut().chain(
        state
            .doc
            .pages
            .iter_mut()
            .flatten()
            .flat_map(|page| page.children.iter_mut()),
    );
    for node in all_roots {
        if node.id_str() == id {
            node.base_mut().name = Some(name.to_string());
        }
    }
    state.mark_document_changed();
}

#[test]
#[ignore = "owner-run measurement; needs OP_MERGE_BENCH_DOC"]
fn auto_merge_bench_on_a_real_document() {
    let _guard = lock();
    let source = std::env::var("OP_MERGE_BENCH_DOC").expect("set OP_MERGE_BENCH_DOC");
    let dir = temp_dir("merge-bench");
    let path = dir.join("big.op");
    std::fs::copy(&source, &path).expect("copy the document (read-only source)");
    eprintln!(
        "[bench] file {:.1} MiB",
        std::fs::metadata(&path).unwrap().len() as f64 / 1048576.0
    );
    let idle = resident_mib();

    let mut app = DesktopApp::new(None);
    let started = Instant::now();
    assert!(app.open_document_tab(path.clone()));
    eprintln!(
        "[bench] open: {:.0} ms",
        started.elapsed().as_secs_f64() * 1e3
    );
    let opened = resident_mib();

    let started = Instant::now();
    app.sweep_disk_baselines();
    eprintln!(
        "[bench] base snapshot: {:.0} ms",
        started.elapsed().as_secs_f64() * 1e3
    );
    let with_base = resident_mib();
    let node_count = {
        let state = app.host.editor_state();
        state.doc.children.len()
            + state
                .doc
                .pages
                .iter()
                .flatten()
                .map(|page| page.children.len())
                .sum::<usize>()
    };
    eprintln!("[bench] top-level nodes: {node_count}");
    let (mine_id, theirs_id) = first_two_root_ids(app.host.editor_state());

    // THEIRS: the same document with one other top-level node renamed.
    let mut theirs_state =
        op_host_services::doc_io::load_editor_state(&path, op_editor_core::Locale::EnUs).unwrap();
    rename_any_root(&mut theirs_state, &theirs_id, "renamed by theirs");
    let theirs_path = dir.join("theirs.op");
    save_to_path(&theirs_state, &theirs_path).unwrap();
    drop(theirs_state);
    let before_merge = resident_mib();

    rename_any_root(app.host.editor_state_mut(), &mine_id, "renamed by me");
    std::fs::rename(&theirs_path, &path).unwrap();
    settle(&path);

    let started = Instant::now();
    assert!(check_all(&mut app));
    eprintln!(
        "[bench] check + merge + backup + install: {:.0} ms",
        started.elapsed().as_secs_f64() * 1e3
    );
    let merged = resident_mib();
    assert!(app.document_is_dirty());
    assert!(!marked(&app, &path));

    eprintln!(
        "[bench] resident MiB: idle {idle:.0}, opened {opened:.0}, with base {with_base:.0} \
         (base costs {:.0}), before merge {before_merge:.0}, after merge {merged:.0}",
        with_base - opened
    );

    // parse(save(doc)) == doc on this very document: a base taken from a
    // written document must equal what the loader makes of the file.
    let round_trip = dir.join("round-trip.op");
    save_to_path(app.host.editor_state(), &round_trip).unwrap();
    let reloaded =
        op_host_services::doc_io::load_editor_state(&round_trip, op_editor_core::Locale::EnUs)
            .unwrap();
    let identical = op_editor_core::SharedDoc::capture(&app.host.editor_state().doc, None)
        == op_editor_core::SharedDoc::capture(&reloaded.doc, None);
    eprintln!("[bench] parse(save(doc)) == doc: {identical}");
    assert!(identical, "the written document differs from its own parse");
    let _ = std::fs::remove_dir_all(dir);
}
