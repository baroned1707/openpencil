//! Section manifest and delta of an anchored `codegen_export`.
//!
//! A section is one exported root (a node of `nodeIds`, or a root of the page).
//! `contentHash` is a hash of the code the generator wrote for that section,
//! because that code is what an agent rewrites: if it is unchanged there is
//! nothing to rewrite, whatever else in the document moved. The code that is
//! not in any section (the HTML head with its motion rules, the React wrapper)
//! is the shell; it is hashed the same way and listed as one extra entry whose
//! `anchor` is the empty string, which no node id can be.
//!
//! The hash is for change detection only, not security: 64-bit FNV-1a, written
//! out here because a manifest is saved between runs and processes, so the
//! algorithm must not change with the toolchain (`DefaultHasher` may).

use std::collections::BTreeSet;

use op_codegen::AnchoredExport;
use serde_json::{json, Value};

/// `anchor` of the entry that stands for the code outside every section.
pub(crate) const SHELL_ANCHOR: &str = "";

/// Hash of `text`: 16 lowercase hex digits of its 64-bit FNV-1a.
pub(crate) fn content_hash(text: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// Hashes of one export: its sections in order, and its shell.
pub(crate) struct Manifest {
    pub sections: Vec<(String, String)>,
    pub shell_hash: String,
}

/// The manifest of `export`, and a warning for each root that is exported
/// twice (the same id in `nodeIds` more than once): only its first section is
/// kept, so every anchor in a manifest is unique.
pub(crate) fn build(export: &AnchoredExport) -> (Manifest, Vec<String>) {
    let mut seen = BTreeSet::new();
    let mut warnings = Vec::new();
    let mut sections = Vec::with_capacity(export.sections.len());
    for section in &export.sections {
        if seen.insert(section.id.as_str()) {
            sections.push((section.id.clone(), content_hash(&section.code)));
        } else {
            warnings.push(format!(
                "node {} is exported more than once; only its first section is in the manifest",
                section.id
            ));
        }
    }
    let manifest = Manifest {
        sections,
        shell_hash: content_hash(&export.shell),
    };
    (manifest, warnings)
}

impl Manifest {
    /// `[{anchor, nodeId, contentHash}]`, the sections in export order and then
    /// the shell entry. Today a section's anchor is its node id.
    pub(crate) fn to_json(&self) -> Value {
        let entry = |anchor: &str, hash: &str| json!({"anchor": anchor, "nodeId": anchor, "contentHash": hash});
        let mut entries: Vec<Value> = self
            .sections
            .iter()
            .map(|(anchor, hash)| entry(anchor, hash))
            .collect();
        entries.push(entry(SHELL_ANCHOR, &self.shell_hash));
        Value::Array(entries)
    }
}
