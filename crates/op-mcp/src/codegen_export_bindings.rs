//! What `codegen_export` leaves out: node `bindings`.
//!
//! A node's `bindings` map (for example `opacity: "$scroll.progress"`) ties a
//! property to runtime state. No `op-codegen` generator emits it, so the
//! exported source is static for those properties. The export result names
//! every node whose bindings were dropped under `warnings` instead of staying
//! silent about it.

use jian_ops_schema::events::Bindings;
use jian_ops_schema::node::PenNode;
use op_editor_core::pen_node_ext::PenNodeExt;

/// Most node lines in one result; the rest are counted in a final line, so
/// the `warnings` array holds at most `MAX_WARNED_NODES + 1` entries.
const MAX_WARNED_NODES: usize = 20;

/// One line per node in `roots` (and below, in document order) that carries a
/// non-empty `bindings` map, then a count line when the list was cut. Empty
/// when no exported node has bindings.
pub(crate) fn dropped_bindings_warnings(roots: &[&PenNode]) -> Vec<String> {
    let mut found = Vec::new();
    for root in roots {
        collect(root, &mut found);
    }
    let total = found.len();
    let mut warnings: Vec<String> = found.into_iter().take(MAX_WARNED_NODES).collect();
    if total > MAX_WARNED_NODES {
        warnings.push(format!(
            "and {} more nodes with bindings; bindings are not exported yet",
            total - MAX_WARNED_NODES
        ));
    }
    warnings
}

fn collect(node: &PenNode, found: &mut Vec<String>) {
    if let Some(bindings) = node_bindings(node).filter(|bindings| !bindings.is_empty()) {
        let base = node.base();
        let name = base
            .name
            .as_deref()
            .map(|name| format!(" '{name}'"))
            .unwrap_or_default();
        let keys: Vec<&str> = bindings.keys().map(String::as_str).collect();
        found.push(format!(
            "node {}{name}: bindings ({}) were dropped; bindings are not exported yet",
            base.id,
            keys.join(", ")
        ));
    }
    for child in node.children_ref().into_iter().flatten() {
        collect(child, found);
    }
}

/// Every variant, no catch-all arm: a node type added later must say whether
/// it carries bindings before this compiles.
fn node_bindings(node: &PenNode) -> Option<&Bindings> {
    match node {
        PenNode::Frame(n) => n.bindings.as_ref(),
        PenNode::Group(n) => n.bindings.as_ref(),
        PenNode::Rectangle(n) => n.bindings.as_ref(),
        PenNode::Ellipse(n) => n.bindings.as_ref(),
        PenNode::Line(n) => n.bindings.as_ref(),
        PenNode::Polygon(n) => n.bindings.as_ref(),
        PenNode::Path(n) => n.bindings.as_ref(),
        PenNode::Text(n) => n.bindings.as_ref(),
        PenNode::TextInput(n) => n.bindings.as_ref(),
        PenNode::Image(n) => n.bindings.as_ref(),
        PenNode::IconFont(n) => n.bindings.as_ref(),
        PenNode::TextArea(n) => n.bindings.as_ref(),
        PenNode::Select(n) => n.bindings.as_ref(),
        PenNode::Switch(n) => n.bindings.as_ref(),
        PenNode::Checkbox(n) => n.bindings.as_ref(),
        PenNode::Slider(n) => n.bindings.as_ref(),
        PenNode::RadioGroup(n) => n.bindings.as_ref(),
        PenNode::NumberInput(n) => n.bindings.as_ref(),
        PenNode::Progress(n) => n.bindings.as_ref(),
        PenNode::Tabs(n) => n.bindings.as_ref(),
        PenNode::Ref(n) => n.bindings.as_ref(),
    }
}
