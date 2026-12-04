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

use std::collections::{BTreeMap, BTreeSet};

use op_codegen::AnchoredExport;
use serde_json::{json, Value};

/// `anchor` of the entry that stands for the code outside every section.
pub(crate) const SHELL_ANCHOR: &str = "";
/// Largest `previousManifest` accepted, in bytes.
const MAX_PREVIOUS_BYTES: usize = 1 << 20;
/// Largest number of entries a `previousManifest` may hold.
const MAX_PREVIOUS_ENTRIES: usize = 10_000;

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

/// The manifest of an earlier export, as the caller passed it back.
pub(crate) struct Previous {
    sections: BTreeMap<String, String>,
    /// `None` when the manifest has no shell entry: the shell counts as changed.
    shell_hash: Option<String>,
}

/// Parse `previousManifest`: a JSON array of `{anchor, contentHash}` objects
/// (extra keys such as `nodeId` are ignored), or the whole earlier result
/// object, whose `manifest` array is used.
pub(crate) fn parse_previous(raw: &str) -> Result<Previous, String> {
    let raw = raw.trim();
    if raw.len() > MAX_PREVIOUS_BYTES {
        return Err(format!(
            "previousManifest is {} bytes; the limit is {MAX_PREVIOUS_BYTES}",
            raw.len()
        ));
    }
    let value: Value = serde_json::from_str(raw)
        .map_err(|e| format!("previousManifest must be a JSON array of manifest entries: {e}"))?;
    let entries = match &value {
        Value::Array(entries) => entries,
        Value::Object(object) => match object.get("manifest") {
            Some(Value::Array(entries)) => entries,
            _ => return Err("previousManifest must be a JSON array of manifest entries".into()),
        },
        _ => return Err("previousManifest must be a JSON array of manifest entries".into()),
    };
    if entries.len() > MAX_PREVIOUS_ENTRIES {
        return Err(format!(
            "previousManifest has {} entries; the limit is {MAX_PREVIOUS_ENTRIES}",
            entries.len()
        ));
    }
    let mut previous = Previous {
        sections: BTreeMap::new(),
        shell_hash: None,
    };
    for (index, entry) in entries.iter().enumerate() {
        let field = |name: &str| entry.get(name).and_then(Value::as_str);
        let (Some(anchor), Some(hash)) = (field("anchor"), field("contentHash")) else {
            return Err(format!(
                "previousManifest entry {index} needs string fields anchor and contentHash"
            ));
        };
        if anchor == SHELL_ANCHOR {
            if previous.shell_hash.replace(hash.to_string()).is_some() {
                return Err(
                    "previousManifest lists the shell entry (empty anchor) more than once".into(),
                );
            }
        } else if previous
            .sections
            .insert(anchor.to_string(), hash.to_string())
            .is_some()
        {
            return Err(format!(
                "previousManifest lists the anchor {anchor:?} more than once"
            ));
        }
    }
    Ok(previous)
}

/// What differs between an export and its previous manifest.
pub(crate) struct Delta {
    /// Anchors whose hash differs or that are new, in export order.
    pub changed: Vec<String>,
    pub unchanged: Vec<String>,
    /// Anchors the previous manifest has and this export does not.
    pub removed: Vec<String>,
    pub shell_changed: bool,
}

impl Manifest {
    pub(crate) fn diff(&self, previous: &Previous) -> Delta {
        let mut delta = Delta {
            changed: Vec::new(),
            unchanged: Vec::new(),
            removed: Vec::new(),
            shell_changed: previous.shell_hash.as_deref() != Some(self.shell_hash.as_str()),
        };
        for (anchor, hash) in &self.sections {
            if previous.sections.get(anchor) == Some(hash) {
                delta.unchanged.push(anchor.clone());
            } else {
                delta.changed.push(anchor.clone());
            }
        }
        let current: BTreeSet<&str> = self.sections.iter().map(|(a, _)| a.as_str()).collect();
        delta.removed = previous
            .sections
            .keys()
            .filter(|anchor| !current.contains(anchor.as_str()))
            .cloned()
            .collect();
        delta
    }
}

impl Delta {
    /// Write the delta into the result `out`: the three anchor lists,
    /// `shellChanged`, and `sections` with the code of each changed section.
    /// The whole-file `code` and `files` are dropped unless the shell changed,
    /// because a delta that left them in would save nothing.
    pub(crate) fn write(&self, out: &mut Value, export: &AnchoredExport) {
        let sections: Vec<Value> = self
            .changed
            .iter()
            .filter_map(|anchor| {
                export
                    .sections
                    .iter()
                    .find(|section| &section.id == anchor)
                    .map(
                        |section| json!({"anchor": anchor, "nodeId": anchor, "code": section.code}),
                    )
            })
            .collect();
        out["changed"] = json!(self.changed);
        out["unchanged"] = json!(self.unchanged);
        out["removed"] = json!(self.removed);
        out["shellChanged"] = json!(self.shell_changed);
        out["sections"] = Value::Array(sections);
        if !self.shell_changed {
            if let Some(object) = out.as_object_mut() {
                object.remove("code");
                object.remove("files");
            }
        }
    }
}
