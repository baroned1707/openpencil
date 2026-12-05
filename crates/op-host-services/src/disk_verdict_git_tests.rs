//! The owner's real scenario, with real git: a `checkout` / `merge` in a
//! checkout (or a linked worktree) rewrites a tracked file under the editor,
//! sometimes with identical bytes. Skipped when `git` is not on PATH.

use std::path::{Path, PathBuf};
use std::process::Command;

use super::*;
use crate::content_hash::hash_bytes;
use crate::disk_fingerprint::DiskBaseline;
use crate::git_activity::git_head_moved_since;

fn git(dir: &Path, args: &[&str]) -> bool {
    Command::new("git")
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "init.defaultBranch=main",
        ])
        .args(args)
        .output()
        .map(|output| {
            if !output.status.success() {
                eprintln!("git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
            }
            output.status.success()
        })
        .unwrap_or(false)
}

fn git_available() -> bool {
    Command::new("git")
        .arg("--version")
        .output()
        .is_ok_and(|output| output.status.success())
}

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "openpencil-verdict-git-{tag}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.canonicalize().unwrap()
}

fn baseline_of(file: &Path) -> DiskBaseline {
    let bytes = std::fs::read(file).unwrap();
    DiskBaseline::new(
        DiskFingerprint::capture(file).unwrap(),
        Some(hash_bytes(&bytes)),
    )
}

fn pause() {
    // File times have a granularity; make a later write visibly later.
    std::thread::sleep(std::time::Duration::from_millis(30));
}

#[test]
fn git_rewrites_are_a_touch_when_the_bytes_match_and_a_change_when_they_do_not() {
    if !git_available() {
        eprintln!("git is not on PATH: skipping");
        return;
    }
    let root = scratch("repo");
    let repo = root.join("main");
    std::fs::create_dir_all(repo.join("designs")).unwrap();
    assert!(git(&repo, &["init", "-q", "-b", "main"]));
    let file = repo.join("designs/design.op");
    std::fs::write(&file, b"{\"version\":\"1\",\"name\":\"v1\"}").unwrap();
    assert!(git(&repo, &["add", "."]));
    assert!(git(&repo, &["commit", "-q", "-m", "v1"]));

    // A branch, kept in a linked worktree, that rewrites the file.
    let worktree = root.join("worktree");
    assert!(git(
        &repo,
        &[
            "worktree",
            "add",
            "-q",
            // git on Windows rejects the `\\?\` verbatim prefix `canonicalize` adds.
            worktree.to_str().unwrap().trim_start_matches(r"\\?\"),
            "-b",
            "feature"
        ]
    ));
    let worktree_file = worktree.join("designs/design.op");
    std::fs::write(
        &worktree_file,
        b"{\"version\":\"1\",\"name\":\"v2, from the agent\"}",
    )
    .unwrap();
    assert!(git(&worktree, &["commit", "-q", "-a", "-m", "v2"]));

    // The editor has the main checkout's file open.
    let baseline = baseline_of(&file);

    // (1) `checkout feature` then back: the file is rewritten with the SAME bytes.
    pause();
    assert!(git(&repo, &["checkout", "-q", "--detach", "feature"]));
    assert!(git(&repo, &["checkout", "-q", "main"]));
    crate::test_rewrite::make_rewrite_visible(&file);
    let rewritten = DiskFingerprint::capture(&file).unwrap();
    assert_ne!(
        rewritten, baseline.fingerprint,
        "precondition: git really rewrote the file (new inode / mtime)"
    );
    match judge(&baseline, &file, || None) {
        DiskVerdict::Touched(refreshed) => assert_eq!(refreshed.fingerprint, rewritten),
        other => panic!("identical bytes rewritten by git must be a touch, got {other:?}"),
    }
    assert!(
        git_head_moved_since(&file, baseline.recorded_at),
        "and the prompt could say that git moved HEAD"
    );

    // (2) `merge feature` brings different bytes into the main checkout.
    let baseline = match judge(&baseline, &file, || None) {
        DiskVerdict::Touched(refreshed) => refreshed,
        other => panic!("{other:?}"),
    };
    pause();
    assert!(git(&repo, &["merge", "-q", "feature"]));
    assert_eq!(
        std::fs::read(&file).unwrap(),
        std::fs::read(&worktree_file).unwrap(),
        "precondition: the merge changed the bytes"
    );
    assert!(matches!(
        judge(&baseline, &file, || None),
        DiskVerdict::Changed(_)
    ));

    // (3) A commit in the LINKED worktree is found through its `.git` file.
    let since = std::time::SystemTime::now();
    pause();
    std::fs::write(&worktree_file, b"{\"version\":\"1\",\"name\":\"v3\"}").unwrap();
    assert!(git(&worktree, &["commit", "-q", "-a", "-m", "v3"]));
    assert!(
        git_head_moved_since(&worktree_file, since),
        "HEAD of a linked worktree is resolved through its .git file"
    );
    let _ = std::fs::remove_dir_all(root);
}
