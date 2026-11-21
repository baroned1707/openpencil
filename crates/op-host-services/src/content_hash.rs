//! SHA-256 of a document file's bytes: what the editor read or wrote, kept
//! beside the cheap [`crate::disk_fingerprint::DiskFingerprint`] so a file that
//! was only touched or rewritten with identical bytes (a `git checkout` /
//! `merge` in another worktree does exactly that) is not mistaken for a change.
//!
//! The hash is never computed to decide "did this change?" on every save: the
//! fingerprint answers that. It is taken once from bytes already in hand (the
//! load maps the file, the save streams it) and read back from disk only when
//! the fingerprint differs.

use std::io::{self, Read, Write};
use std::path::Path;

use sha2::{Digest, Sha256};

/// SHA-256 of a file's content.
pub type ContentHash = [u8; 32];

/// Files above this are never hashed: a difference is simply "changed". A
/// 256 MiB read on the UI thread would stall longer than the question is worth.
pub const MAX_HASHED_BYTES: u64 = 256 * 1024 * 1024;

pub fn hash_bytes(bytes: &[u8]) -> ContentHash {
    Sha256::digest(bytes).into()
}

/// Hash `path` by streaming it, so a 17 MB document is never held in memory.
pub fn hash_file(path: &Path) -> io::Result<ContentHash> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; 1024 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            return Ok(hasher.finalize().into());
        }
        hasher.update(&buffer[..read]);
    }
}

/// A `Write` that hashes and counts what passes through it. Wrapped around the
/// file UNDER the save's `BufWriter`, so the hasher sees large blocks.
pub struct HashingWriter<W> {
    inner: W,
    hasher: Sha256,
    written: u64,
}

impl<W: Write> HashingWriter<W> {
    pub fn new(inner: W) -> Self {
        Self {
            inner,
            hasher: Sha256::new(),
            written: 0,
        }
    }

    /// The wrapped writer, the hash of everything written and its length.
    pub fn finish(self) -> (W, ContentHash, u64) {
        (self.inner, self.hasher.finalize().into(), self.written)
    }
}

impl<W: Write> Write for HashingWriter<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let accepted = self.inner.write(buf)?;
        self.hasher.update(&buf[..accepted]);
        self.written += accepted as u64;
        Ok(accepted)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

/// The length and hash of the bytes a write would produce, without writing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WriteProbe {
    pub len: u64,
    pub hash: ContentHash,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_hash_equals_the_hash_of_its_bytes() {
        let dir =
            std::env::temp_dir().join(format!("openpencil-content-hash-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.op");
        let bytes: Vec<u8> = (0..3_000_000_u32).map(|n| (n % 251) as u8).collect();
        std::fs::write(&file, &bytes).unwrap();
        assert_eq!(hash_file(&file).unwrap(), hash_bytes(&bytes));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_hashing_writer_sees_exactly_what_it_forwards() {
        let mut writer = HashingWriter::new(Vec::new());
        writer.write_all(b"hello ").unwrap();
        writer.write_all(b"world").unwrap();
        let (inner, hash, written) = writer.finish();
        assert_eq!(inner, b"hello world");
        assert_eq!(hash, hash_bytes(b"hello world"));
        assert_eq!(written, 11);
    }
}
