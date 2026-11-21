//! Did git move HEAD in the repository a file lives in, after a given time?
//!
//! Used only to add one hint line to the "file changed on disk" prompt: a
//! `checkout` / `merge` / `pull` rewrites tracked files behind the editor, and
//! the owner's worktrees make that the usual cause. File system only (no
//! `git` process, so safe on the UI thread): resolve the git dir, which for a
//! linked worktree is named by a `.git` FILE, and compare the modification
//! times of the files git touches when HEAD moves.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Whether HEAD of the repository holding `file` moved after `since`. `false`
/// when `file` is in no repository or nothing can be read: no hint then.
pub fn git_head_moved_since(file: &Path, since: SystemTime) -> bool {
    let Some(git_dir) = resolve_git_dir(file) else {
        return false;
    };
    let mut directories = vec![git_dir.clone()];
    // A linked worktree keeps its own HEAD, but branch moves are logged in the
    // main repository too.
    if let Some(common) = common_dir(&git_dir) {
        directories.push(common);
    }
    directories.iter().any(|directory| {
        ["HEAD", "ORIG_HEAD", "logs/HEAD"]
            .iter()
            .any(|name| modified_after(&directory.join(name), since))
    })
}

fn modified_after(path: &Path, since: SystemTime) -> bool {
    std::fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .is_ok_and(|modified| modified > since)
}

/// The git directory for `file`: `<root>/.git` when it is a directory, or the
/// target of its `gitdir:` line when it is a file (a linked worktree or a
/// submodule).
pub(crate) fn resolve_git_dir(file: &Path) -> Option<PathBuf> {
    let mut directory = file.parent()?;
    loop {
        let dot_git = directory.join(".git");
        match std::fs::metadata(&dot_git) {
            Ok(metadata) if metadata.is_dir() => return Some(dot_git),
            Ok(_) => {
                let text = std::fs::read_to_string(&dot_git).ok()?;
                let target = text.lines().find_map(|line| line.strip_prefix("gitdir:"))?;
                let target = Path::new(target.trim());
                let resolved = if target.is_absolute() {
                    target.to_path_buf()
                } else {
                    directory.join(target)
                };
                return resolved.canonicalize().ok().filter(|path| path.is_dir());
            }
            Err(_) => {}
        }
        directory = directory.parent()?;
    }
}

/// The shared git directory of a linked worktree (its `commondir` file), if any.
fn common_dir(git_dir: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(git_dir.join("commondir")).ok()?;
    let target = Path::new(text.trim());
    let resolved = if target.is_absolute() {
        target.to_path_buf()
    } else {
        git_dir.join(target)
    };
    resolved.canonicalize().ok().filter(|path| path.is_dir())
}

#[cfg(test)]
#[path = "git_activity_tests.rs"]
mod tests;
