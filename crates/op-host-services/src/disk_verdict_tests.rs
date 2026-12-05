use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use super::*;
use crate::content_hash::hash_bytes;

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("openpencil-verdict-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A baseline of `file` as the editor records it after reading `bytes`.
fn baseline_of(file: &Path, bytes: &[u8]) -> DiskBaseline {
    std::fs::write(file, bytes).unwrap();
    DiskBaseline::new(
        DiskFingerprint::capture(file).unwrap(),
        Some(hash_bytes(bytes)),
    )
}

fn never_asked() -> Option<WriteProbe> {
    panic!("the bytes to write must not be worked out when the content already decides");
}

#[test]
fn an_untouched_file_is_unchanged() {
    let dir = scratch("same");
    let file = dir.join("a.op");
    let baseline = baseline_of(&file, b"one");
    assert_eq!(judge(&baseline, &file, never_asked), DiskVerdict::Unchanged);
}

#[test]
fn a_new_mtime_with_the_same_bytes_is_only_a_touch() {
    let dir = scratch("touch");
    let file = dir.join("a.op");
    let baseline = baseline_of(&file, b"same bytes");
    let later = SystemTime::now() + Duration::from_secs(120);
    std::fs::File::options()
        .write(true)
        .open(&file)
        .unwrap()
        .set_modified(later)
        .unwrap();
    assert_ne!(
        DiskFingerprint::capture(&file).unwrap(),
        baseline.fingerprint
    );
    match judge(&baseline, &file, never_asked) {
        DiskVerdict::Touched(refreshed) => {
            assert_eq!(
                refreshed.fingerprint,
                DiskFingerprint::capture(&file).unwrap()
            );
            assert_eq!(refreshed.content, baseline.content);
        }
        other => panic!("expected a touch, got {other:?}"),
    }
}

#[test]
fn a_rename_over_with_identical_bytes_and_a_new_inode_is_only_a_touch() {
    let dir = scratch("rename");
    let file = dir.join("a.op");
    let baseline = baseline_of(&file, b"same bytes");
    let replacement = dir.join(".a.op.tmp");
    std::fs::write(&replacement, b"same bytes").unwrap();
    std::fs::rename(&replacement, &file).unwrap();
    crate::test_rewrite::make_rewrite_visible(&file);
    assert_ne!(
        DiskFingerprint::capture(&file).unwrap(),
        baseline.fingerprint,
        "precondition: the rewrite must look different to the fingerprint"
    );
    assert!(matches!(
        judge(&baseline, &file, never_asked),
        DiskVerdict::Touched(_)
    ));
}

#[test]
fn different_bytes_are_a_real_change_even_with_the_same_length() {
    let dir = scratch("real");
    let file = dir.join("a.op");
    let baseline = baseline_of(&file, b"one");
    std::thread::sleep(Duration::from_millis(20));
    std::fs::write(&file, b"two").unwrap();
    assert!(matches!(
        judge(&baseline, &file, || None),
        DiskVerdict::Changed(_)
    ));
}

#[test]
fn a_file_that_already_holds_the_bytes_to_write_needs_no_prompt() {
    let dir = scratch("same-as-write");
    let file = dir.join("a.op");
    let baseline = baseline_of(&file, b"mine");
    std::thread::sleep(Duration::from_millis(20));
    std::fs::write(&file, b"theirs, but also what I write").unwrap();
    let wanted = b"theirs, but also what I write";
    let probe = || {
        Some(WriteProbe {
            len: wanted.len() as u64,
            hash: hash_bytes(wanted),
        })
    };
    assert_eq!(judge(&baseline, &file, probe), DiskVerdict::WouldWriteSame);
    let other = Cell::new(false);
    let verdict = judge(&baseline, &file, || {
        other.set(true);
        Some(WriteProbe {
            len: 5,
            hash: hash_bytes(b"other"),
        })
    });
    assert!(other.get());
    assert_eq!(
        verdict,
        DiskVerdict::Changed(ChangedFacts {
            current: DiskFingerprint::capture(&file).unwrap(),
            would_write_len: Some(5),
        })
    );
}

#[test]
fn a_record_without_a_hash_keeps_the_fingerprint_only_behaviour() {
    let dir = scratch("nohash");
    let file = dir.join("a.op");
    std::fs::write(&file, b"one").unwrap();
    let baseline = DiskBaseline::from(DiskFingerprint::capture(&file).unwrap());
    let later = SystemTime::now() + Duration::from_secs(120);
    std::fs::File::options()
        .write(true)
        .open(&file)
        .unwrap()
        .set_modified(later)
        .unwrap();
    assert!(matches!(
        judge(&baseline, &file, || None),
        DiskVerdict::Changed(_)
    ));
    assert!(matches!(
        judge(&DiskBaseline::stale(), &file, || None),
        DiskVerdict::Changed(_)
    ));
}

#[test]
fn a_deleted_file_is_missing_and_an_unseen_one_is_a_change() {
    let dir = scratch("missing");
    let file = dir.join("a.op");
    let baseline = baseline_of(&file, b"one");
    std::fs::remove_file(&file).unwrap();
    assert_eq!(judge(&baseline, &file, || None), DiskVerdict::Missing);
    let missing = DiskBaseline::from(DiskFingerprint::Missing);
    assert_eq!(judge(&missing, &file, || None), DiskVerdict::Unchanged);
    std::fs::write(&file, b"x").unwrap();
    assert!(matches!(
        judge(&missing, &file, || None),
        DiskVerdict::Changed(_)
    ));
}
