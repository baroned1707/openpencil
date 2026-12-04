//! `unnamedNodes`: nodes a write created (or whose name it removed) that carry
//! no usable `name`, so the layer tree reads as a column of "Frame" rows.
//!
//! Only the external MCP write path asks for it. It takes a
//! [`NodeNameSnapshot`] of the target page before the write and passes it in
//! `PostWriteExtras`; without one (the in-app loop, the headless eval) the scan
//! is skipped and no key is produced, so those outputs stay byte-identical.
//!
//! What counts as unnamed, read from how names are stored and shown:
//! - `name` is absent or only whitespace. There is no generated default name
//!   in the write path, and the layer panel falls back to the bare kind label
//!   for every node, text included (`name ?? "Text"`), so an absent name is
//!   the only "default" there is.
//! - a text node with non-blank content is exempt. That is a product
//!   decision, not something the layer panel does: the panel would still show
//!   "Text", but the content is on the canvas and naming every label would
//!   bury the real structure in noise.
//! - a node is reported only when this write introduced it (its id was not on
//!   the page before) or changed its name; an old unnamed node is never
//!   re-reported behind an unrelated write.

use std::collections::HashMap;

use jian_ops_schema::node::text::TextContent;
use jian_ops_schema::node::PenNode;
use op_editor_core::pen_node_ext::PenNodeExt;
use op_editor_core::EditorState;

/// `name` of every node on one page, by node id, taken before a write.
#[derive(Debug, Default, Clone)]
pub struct NodeNameSnapshot(HashMap<String, Option<String>>);

impl NodeNameSnapshot {
    /// The names on page `page_index` (an out-of-range index captures nothing,
    /// so every node then counts as new).
    pub fn capture(state: &EditorState, page_index: usize) -> Self {
        let mut names = HashMap::new();
        if let Some(roots) = page_roots(state, page_index) {
            collect(roots, &mut names);
        }
        Self(names)
    }

    fn is_new_or_renamed(&self, id: &str, name: Option<&str>) -> bool {
        self.0
            .get(id)
            .is_none_or(|before| before.as_deref() != name)
    }
}

fn page_roots(state: &EditorState, page_index: usize) -> Option<&[PenNode]> {
    match state.doc.pages.as_deref() {
        Some(pages) if !pages.is_empty() => {
            pages.get(page_index).map(|page| page.children.as_slice())
        }
        _ => (page_index == 0).then_some(state.doc.children.as_slice()),
    }
}

fn collect(nodes: &[PenNode], names: &mut HashMap<String, Option<String>>) {
    for node in nodes {
        let base = node.base();
        names.insert(base.id.clone(), base.name.clone());
        if let Some(children) = node.children() {
            collect(children, names);
        }
    }
}

/// One line per unnamed node on the active page that `before` shows this write
/// introduced or renamed, in document order.
pub(super) fn scan_unnamed_nodes(state: &EditorState, before: &NodeNameSnapshot) -> Vec<String> {
    let mut lines = Vec::new();
    walk(state.active_children(), before, &mut lines);
    lines
}

fn walk(nodes: &[PenNode], before: &NodeNameSnapshot, lines: &mut Vec<String>) {
    for node in nodes {
        let base = node.base();
        let name = base.name.as_deref();
        if is_unnamed(node) && before.is_new_or_renamed(&base.id, name) {
            lines.push(format!("node {} ({}) has no name", base.id, kind(node)));
        }
        if let Some(children) = node.children() {
            walk(children, before, lines);
        }
    }
}

fn is_unnamed(node: &PenNode) -> bool {
    if node
        .base()
        .name
        .as_deref()
        .is_some_and(|name| !name.trim().is_empty())
    {
        return false;
    }
    !text_labels_itself(node)
}

/// A text node whose content has visible characters reads as itself.
fn text_labels_itself(node: &PenNode) -> bool {
    let PenNode::Text(text) = node else {
        return false;
    };
    match &text.content {
        TextContent::Plain(content) => !content.trim().is_empty(),
        TextContent::Styled(runs) => runs.iter().any(|run| !run.text.trim().is_empty()),
    }
}

fn kind(node: &PenNode) -> &'static str {
    match node {
        PenNode::Frame(_) => "frame",
        PenNode::Group(_) => "group",
        PenNode::Rectangle(_) => "rectangle",
        PenNode::Ellipse(_) => "ellipse",
        PenNode::Polygon(_) => "polygon",
        PenNode::Line(_) => "line",
        PenNode::Text(_) => "text",
        PenNode::Path(_) => "path",
        PenNode::TextInput(_) => "text_input",
        PenNode::TextArea(_) => "text_area",
        PenNode::Select(_) => "select",
        PenNode::Switch(_) => "switch",
        PenNode::Checkbox(_) => "checkbox",
        PenNode::Slider(_) => "slider",
        PenNode::RadioGroup(_) => "radio_group",
        PenNode::NumberInput(_) => "number_input",
        PenNode::Progress(_) => "progress",
        PenNode::Tabs(_) => "tabs",
        PenNode::Image(_) => "image",
        PenNode::IconFont(_) => "icon_font",
        PenNode::Ref(_) => "ref",
    }
}
