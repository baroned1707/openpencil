use super::*;
use crate::content_hash::hash_file;

fn scratch(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "openpencil-stream-save-{tag}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn the_returned_hash_is_the_hash_of_the_file_on_disk() {
    let dir = scratch("hash");
    let file = dir.join("a.op");
    let state = EditorState::starter();
    let hash = save_to_path_hashed(&state, &file).expect("saves");
    assert_eq!(hash, hash_file(&file).unwrap());
}

#[test]
fn a_probe_predicts_the_written_file_exactly() {
    // Serialization must be deterministic, or "the disk already holds my
    // version" could never fire.
    let dir = scratch("probe");
    let file = dir.join("a.op");
    let state = EditorState::starter();
    let probe = probe_save_bytes(&state).expect("probe");
    let again = probe_save_bytes(&state).expect("probe again");
    assert_eq!(probe, again, "two serializations of one state differ");
    save_to_path_hashed(&state, &file).expect("saves");
    assert_eq!(probe.len, std::fs::metadata(&file).unwrap().len());
    assert_eq!(probe.hash, hash_file(&file).unwrap());
}

#[test]
fn a_snapshot_save_hashes_what_it_wrote() {
    let dir = scratch("snapshot");
    let file = dir.join("a.op");
    let state = EditorState::starter();
    let snapshot = super::super::CanonicalSaveSnapshot::capture(&state);
    let hash = save_snapshot_to_path_hashed(&snapshot, &file).expect("saves");
    assert_eq!(hash, hash_file(&file).unwrap());
    assert_eq!(probe_save_bytes(&state).unwrap().hash, hash);
}

/// Cost of the content hash on a real, large document. Run by hand:
/// `OPENPENCIL_COST_FILE=/path/big.op cargo test -p op-host-services --release -- --ignored --nocapture hash_cost`
#[test]
#[ignore = "measurement; needs OPENPENCIL_COST_FILE"]
fn hash_cost_on_a_large_document() {
    let Some(file) = std::env::var_os("OPENPENCIL_COST_FILE") else {
        return;
    };
    let file = std::path::PathBuf::from(file);
    let size = std::fs::metadata(&file).unwrap().len();
    let timed = |label: &str, run: &mut dyn FnMut()| {
        let started = std::time::Instant::now();
        run();
        eprintln!(
            "[cost] {label}: {:.1} ms ({size} bytes)",
            started.elapsed().as_secs_f64() * 1e3
        );
    };
    timed("hash_file (stream read + sha256)", &mut || {
        hash_file(&file).unwrap();
    });
    let bytes = std::fs::read(&file).unwrap();
    timed("sha256 of bytes in memory", &mut || {
        crate::content_hash::hash_bytes(&bytes);
    });
    let mut state = None;
    timed("load (parse, includes the load-time hash)", &mut || {
        state = Some(
            crate::doc_io::load_editor_state_with_report(&file, op_editor_core::Locale::EnUs)
                .unwrap()
                .state,
        );
    });
    let state = state.unwrap();
    timed(
        "probe_save_bytes (serialize into a hashing sink)",
        &mut || {
            probe_save_bytes(&state).unwrap();
        },
    );
    let out = file.with_extension("cost-copy.op");
    timed(
        "save_to_path_hashed (serialize + write + hash)",
        &mut || {
            save_to_path_hashed(&state, &out).unwrap();
        },
    );
    timed("save_to_path (serialize + write, no hash)", &mut || {
        crate::doc_io::save_to_path(&state, &out).unwrap();
    });
    let _ = std::fs::remove_file(out);
}
