use super::*;
use crate::recovery_store::{RecoveryManifest, SnapshotReason};
use op_host_services::content_hash::hash_bytes;
use std::path::PathBuf;

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "openpencil-recovery-base-{tag}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch dir");
    dir
}

fn base_of(path: &Path, bytes: &[u8]) -> RecoveryBase {
    let baseline = DiskBaseline::new(
        DiskFingerprint::capture(path).unwrap(),
        Some(hash_bytes(bytes)),
    );
    RecoveryBase::from_baseline(&baseline).expect("a real file with a hash")
}

#[test]
fn only_a_real_file_with_a_known_hash_makes_a_base() {
    let dir = scratch("from");
    let file = dir.join("a.op");
    std::fs::write(&file, b"one").unwrap();
    let fingerprint = DiskFingerprint::capture(&file).unwrap();
    assert!(RecoveryBase::from_baseline(&DiskBaseline::stale()).is_none());
    assert!(
        RecoveryBase::from_baseline(&DiskBaseline::from_fingerprint(DiskFingerprint::Missing))
            .is_none()
    );
    assert!(
        RecoveryBase::from_baseline(&DiskBaseline::from_fingerprint(fingerprint)).is_none(),
        "no hash, nothing to prove with"
    );
    let base = base_of(&file, b"one");
    assert_eq!(base.sha256.len(), 64);
}

#[test]
fn an_untouched_file_is_unchanged() {
    let dir = scratch("same");
    let file = dir.join("a.op");
    std::fs::write(&file, b"one").unwrap();
    let base = base_of(&file, b"one");
    assert!(matches!(base.check(&file), BaseCheck::Unchanged(_)));
}

#[test]
fn a_touched_or_rewritten_file_with_the_same_bytes_is_unchanged() {
    let dir = scratch("touched");
    let file = dir.join("a.op");
    std::fs::write(&file, b"one").unwrap();
    let base = base_of(&file, b"one");
    std::thread::sleep(std::time::Duration::from_millis(20));
    std::fs::remove_file(&file).unwrap();
    std::fs::write(&file, b"one").unwrap();
    let BaseCheck::Unchanged(baseline) = base.check(&file) else {
        panic!("identical bytes are not a change");
    };
    assert_eq!(
        baseline.fingerprint,
        DiskFingerprint::capture(&file).unwrap(),
        "the record describes the file as it is now"
    );
    assert_eq!(baseline.content, Some(hash_bytes(b"one")));
}

#[test]
fn other_bytes_or_a_missing_file_are_a_change() {
    let dir = scratch("changed");
    let file = dir.join("a.op");
    std::fs::write(&file, b"one").unwrap();
    let base = base_of(&file, b"one");
    std::thread::sleep(std::time::Duration::from_millis(20));
    std::fs::write(&file, b"two").unwrap();
    assert_eq!(base.check(&file), BaseCheck::Changed, "same length");
    std::fs::write(&file, b"three!").unwrap();
    assert_eq!(base.check(&file), BaseCheck::Changed, "other length");
    std::fs::remove_file(&file).unwrap();
    assert_eq!(base.check(&file), BaseCheck::Changed, "gone");
}

#[test]
fn a_damaged_hash_proves_nothing() {
    let dir = scratch("damaged");
    let file = dir.join("a.op");
    std::fs::write(&file, b"one").unwrap();
    for sha256 in ["", "zz", &"g".repeat(64), &"+1".repeat(32)] {
        let mut base = base_of(&file, b"one");
        base.sha256 = sha256.to_string();
        assert_eq!(base.check(&file), BaseCheck::Unknown, "{sha256:?}");
    }
}

fn manifest(base: Option<RecoveryBase>) -> RecoveryManifest {
    RecoveryManifest {
        original_path: Some("/work/a.op".to_string()),
        label: "a.op".to_string(),
        saved_at_unix: 1_700_000_000,
        app_pid: 7,
        launch_id: "L1".to_string(),
        reason: SnapshotReason::Autosnapshot,
        base_saved: true,
        document_id: 3,
        base,
    }
}

#[test]
fn a_manifest_with_a_base_round_trips() {
    let dir = scratch("round-trip");
    let file = dir.join("a.op");
    std::fs::write(&file, b"one").unwrap();
    let original = manifest(Some(base_of(&file, b"one")));
    let text = serde_json::to_string(&original).unwrap();
    let back: RecoveryManifest = serde_json::from_str(&text).unwrap();
    assert_eq!(back, original);
}

#[test]
fn a_manifest_without_a_base_writes_none_and_an_old_one_still_loads() {
    let text = serde_json::to_string(&manifest(None)).unwrap();
    assert!(!text.contains("base\""), "no empty field written: {text}");
    // Exactly what a build before the field wrote.
    let old = r#"{"original_path":"/work/a.op","label":"a.op","saved_at_unix":1700000000,
        "app_pid":7,"launch_id":"L1","reason":"autosnapshot","base_saved":true,"document_id":3}"#;
    let loaded: RecoveryManifest = serde_json::from_str(old).expect("an old manifest loads");
    assert_eq!(loaded, manifest(None));
}
