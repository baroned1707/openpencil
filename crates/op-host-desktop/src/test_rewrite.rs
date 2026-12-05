//! Test helper: make a same-size rewrite visible to `DiskFingerprint`.
//!
//! Unix fingerprints carry the inode, which a rename-over always changes.
//! Windows has none, and two writes inside one file-time tick share a
//! modification time, so a test that needs "the rewrite looks different" must
//! move the time itself. A no-op on Unix.

use std::path::Path;

pub(crate) fn make_rewrite_visible(path: &Path) {
    #[cfg(not(unix))]
    {
        let file = std::fs::OpenOptions::new()
            .write(true)
            .open(path)
            .expect("open for mtime");
        file.set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(2))
            .expect("set mtime");
    }
    #[cfg(unix)]
    let _ = path;
}
