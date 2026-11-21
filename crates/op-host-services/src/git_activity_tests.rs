use std::time::{Duration, SystemTime};

use super::*;

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "openpencil-git-activity-{tag}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn set_modified(path: &Path, when: SystemTime) {
    std::fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(when)
        .unwrap();
}

#[test]
fn a_plain_checkout_reports_a_head_that_moved_after_the_time() {
    let root = scratch("plain");
    let git = root.join(".git");
    std::fs::create_dir_all(git.join("logs")).unwrap();
    std::fs::write(git.join("HEAD"), "ref: refs/heads/main\n").unwrap();
    std::fs::write(git.join("logs/HEAD"), "x").unwrap();
    let file = root.join("designs/design.op");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "{}").unwrap();
    let long_ago = SystemTime::now() - Duration::from_secs(3600);
    for name in ["HEAD", "logs/HEAD"] {
        set_modified(&git.join(name), long_ago);
    }
    let after_the_old_activity = SystemTime::now() - Duration::from_secs(60);
    assert!(!git_head_moved_since(&file, after_the_old_activity));
    set_modified(&git.join("logs/HEAD"), SystemTime::now());
    assert!(git_head_moved_since(&file, after_the_old_activity));
}

#[test]
fn a_linked_worktree_is_resolved_through_its_git_file_and_commondir() {
    let root = scratch("worktree");
    let main_git = root.join("main/.git");
    let worktree_git = main_git.join("worktrees/feature");
    std::fs::create_dir_all(main_git.join("logs")).unwrap();
    std::fs::create_dir_all(&worktree_git).unwrap();
    std::fs::write(worktree_git.join("commondir"), "../..\n").unwrap();
    std::fs::write(worktree_git.join("HEAD"), "ref: refs/heads/feature\n").unwrap();
    std::fs::write(main_git.join("logs/HEAD"), "x").unwrap();
    let checkout = root.join("feature");
    std::fs::create_dir_all(checkout.join("designs")).unwrap();
    // The `.git` of a linked worktree is a FILE, with a relative target here.
    std::fs::write(
        checkout.join(".git"),
        "gitdir: ../main/.git/worktrees/feature\n",
    )
    .unwrap();
    let file = checkout.join("designs/design.op");
    std::fs::write(&file, "{}").unwrap();
    assert_eq!(resolve_git_dir(&file), worktree_git.canonicalize().ok());
    let long_ago = SystemTime::now() - Duration::from_secs(3600);
    set_modified(&worktree_git.join("HEAD"), long_ago);
    set_modified(&main_git.join("logs/HEAD"), long_ago);
    let since = SystemTime::now() - Duration::from_secs(60);
    assert!(!git_head_moved_since(&file, since));
    // A branch move logged in the MAIN repository counts for the worktree too.
    set_modified(&main_git.join("logs/HEAD"), SystemTime::now());
    assert!(git_head_moved_since(&file, since));
}

#[test]
fn a_file_outside_any_repository_gets_no_hint() {
    let root = scratch("none");
    let file = root.join("a.op");
    std::fs::write(&file, "{}").unwrap();
    assert!(!git_head_moved_since(&file, SystemTime::UNIX_EPOCH));
}
