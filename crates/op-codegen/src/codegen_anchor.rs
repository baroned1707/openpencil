//! Node anchors: the `data-op="<nodeId>"` attribute of the HTML and React
//! targets.
//!
//! An anchor lets a tool find the element of a document node in the export
//! (for example to compare the browser's box with the layout engine's). The
//! emitter that writes an anchor also records the node id, so the list of
//! anchored ids is exactly what ended up in the markup: hidden nodes and
//! anything the emitter drops are never in it.

use crate::html_escape;
use jian_ops_schema::node::PenNode;
use op_editor_core::PenNodeExt;

/// Code of an export together with the ids of the nodes it anchors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnchoredExport {
    /// The generated source, with a `data-op` attribute on each anchored element.
    pub code: String,
    /// Ids of the anchored nodes, in the order the elements were written
    /// (parents before their children).
    pub anchors: Vec<String>,
}

/// Collects the anchors an emitter writes. A disabled sink writes nothing,
/// so the output of an emitter that uses it is unchanged.
pub(super) struct Anchors {
    enabled: bool,
    ids: Vec<String>,
}

impl Anchors {
    pub(super) fn off() -> Self {
        Self {
            enabled: false,
            ids: Vec::new(),
        }
    }

    pub(super) fn on() -> Self {
        Self {
            enabled: true,
            ids: Vec::new(),
        }
    }

    /// Record `node` and return its attribute text (` data-op="id"`), or the
    /// empty string when the sink is disabled. Call it once per element
    /// written for a node, before the element's other attributes.
    pub(super) fn attribute(&mut self, node: &PenNode) -> String {
        if !self.enabled {
            return String::new();
        }
        let id = node.id_str();
        self.ids.push(id.to_string());
        format!(" data-op=\"{}\"", html_escape(id))
    }

    pub(super) fn into_ids(self) -> Vec<String> {
        self.ids
    }
}
