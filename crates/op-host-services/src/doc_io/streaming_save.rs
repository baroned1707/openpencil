//! The streaming `.op` writer: serialize through a sibling temp file, hashing
//! the bytes on their way out, then commit by rename.
//!
//! The hash is what the editor later compares a changed-looking file with, so a
//! file that git merely touched is not mistaken for somebody else's edit
//! (`crate::disk_verdict`). It is taken from the bytes as they stream past, so
//! the file is never read back.

use std::io::Write;
use std::path::Path;

use op_editor_core::EditorState;

use super::{canonical_save, commit_staged_document, create_sibling_temp, DocIoError};
use crate::content_hash::{ContentHash, HashingWriter, WriteProbe};

const WRITE_BUFFER_BYTES: usize = 1024 * 1024;

/// [`save_serializable_document_hashed`] without the hash.
pub(super) fn save_serializable_document_with_thumbnails_to_path<
    D: serde::Serialize + jian_ops_schema::image_table::SaveImageOrder + ?Sized,
>(
    document: &D,
    meta: op_pen_loader::EditorMeta,
    thumbnails: &jian_ops_schema::image_thumbs::ImageThumbSnapshot,
    path: &Path,
) -> Result<(), DocIoError> {
    save_serializable_document_hashed(document, meta, thumbnails, path).map(|_| ())
}

fn save_serializable_document_hashed<
    D: serde::Serialize + jian_ops_schema::image_table::SaveImageOrder + ?Sized,
>(
    document: &D,
    meta: op_pen_loader::EditorMeta,
    thumbnails: &jian_ops_schema::image_thumbs::ImageThumbSnapshot,
    path: &Path,
) -> Result<ContentHash, DocIoError> {
    // Write through a sibling temp file so a crash mid-write doesn't
    // leave a half-written file on disk.
    let (tmp, file) = create_sibling_temp(path)?;
    let write_result = (|| {
        // The hasher sits UNDER the buffer so it sees 1 MiB blocks, not the
        // serializer's small pieces.
        let mut writer =
            std::io::BufWriter::with_capacity(WRITE_BUFFER_BYTES, HashingWriter::new(file));
        canonical_save::write_serializable_document_with_thumbnails(
            &mut writer,
            document,
            meta,
            thumbnails,
        )?;
        writer.flush().map_err(|e| DocIoError::Io(e.to_string()))?;
        let hashing = writer
            .into_inner()
            .map_err(|e| DocIoError::Io(e.to_string()))?;
        let (file, hash, _) = hashing.finish();
        drop(file);
        commit_staged_document(&tmp, path)?;
        Ok(hash)
    })();
    if write_result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    write_result
}

/// [`super::save_snapshot_to_path`] that also returns the hash of the bytes
/// written.
pub fn save_snapshot_to_path_hashed(
    snapshot: &super::CanonicalSaveSnapshot,
    path: &Path,
) -> Result<ContentHash, DocIoError> {
    save_serializable_document_hashed(
        snapshot.document(),
        snapshot.editor_meta(),
        snapshot.image_thumbnails(),
        path,
    )
}

/// [`super::save_to_path`] that also returns the hash of the bytes written.
pub fn save_to_path_hashed(state: &EditorState, path: &Path) -> Result<ContentHash, DocIoError> {
    let thumbnails = jian_ops_schema::image_thumbs::capture_snapshot();
    save_serializable_document_hashed(
        &state.doc,
        op_pen_loader::EditorMeta::from_state(state),
        &thumbnails,
        path,
    )
}

/// Serialize `state` exactly as [`super::save_to_path`] would, into a counting,
/// hashing sink: the length and hash of the file a save would produce, without
/// touching the disk. For the rare "does the disk already hold my version?"
/// question; a large document takes as long as a save's serialization.
pub fn probe_save_bytes(state: &EditorState) -> Result<WriteProbe, DocIoError> {
    let thumbnails = jian_ops_schema::image_thumbs::capture_snapshot();
    let mut writer =
        std::io::BufWriter::with_capacity(WRITE_BUFFER_BYTES, HashingWriter::new(std::io::sink()));
    canonical_save::write_serializable_document_with_thumbnails(
        &mut writer,
        &state.doc,
        op_pen_loader::EditorMeta::from_state(state),
        &thumbnails,
    )?;
    writer.flush().map_err(|e| DocIoError::Io(e.to_string()))?;
    let hashing = writer
        .into_inner()
        .map_err(|e| DocIoError::Io(e.to_string()))?;
    let (_, hash, len) = hashing.finish();
    Ok(WriteProbe { len, hash })
}

#[cfg(test)]
#[path = "streaming_save_tests.rs"]
mod tests;
