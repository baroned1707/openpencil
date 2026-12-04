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
    /// The markup of each exported root, in order. A hidden root writes
    /// nothing and has no section.
    pub sections: Vec<ExportSection>,
    /// `code` with every section removed: what the file holds besides the
    /// roots (the HTML head with its motion rules, the React wrapper).
    pub shell: String,
}

/// The code written for one exported root, exactly as it appears in `code`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportSection {
    /// Id of the root node.
    pub id: String,
    /// The root's element and everything inside it. It does not depend on the
    /// other roots: every root is written at the same depth and placement.
    pub code: String,
}

/// Collects the anchors an emitter writes. A disabled sink writes nothing,
/// so the output of an emitter that uses it is unchanged.
pub(super) struct Anchors {
    enabled: bool,
    ids: Vec<String>,
    /// Id and byte range in the output of each root that wrote something.
    sections: Vec<(String, std::ops::Range<usize>)>,
}

impl Anchors {
    pub(super) fn off() -> Self {
        Self {
            enabled: false,
            ids: Vec::new(),
            sections: Vec::new(),
        }
    }

    pub(super) fn on() -> Self {
        Self {
            enabled: true,
            ids: Vec::new(),
            sections: Vec::new(),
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

    /// Record that `root` wrote `out[start..]`. A root that wrote nothing
    /// (a hidden one) has no section.
    pub(super) fn section(&mut self, root: &PenNode, out: &str, start: usize) {
        if self.enabled && out.len() > start {
            self.sections
                .push((root.id_str().to_string(), start..out.len()));
        }
    }

    /// The finished export: `code` with the ids and sections recorded so far.
    pub(super) fn finish(self, code: String) -> AnchoredExport {
        let mut shell = String::with_capacity(code.len());
        let mut sections = Vec::with_capacity(self.sections.len());
        let mut rest = 0;
        for (id, range) in self.sections {
            shell.push_str(&code[rest..range.start]);
            rest = range.end;
            sections.push(ExportSection {
                id,
                code: code[range].to_string(),
            });
        }
        shell.push_str(&code[rest..]);
        AnchoredExport {
            code,
            anchors: self.ids,
            sections,
            shell,
        }
    }
}
