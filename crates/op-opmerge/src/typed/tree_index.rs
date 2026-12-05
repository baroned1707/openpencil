//! The flat, id-keyed form every merge step works on.
//!
//! A [`PenDocument`] is dismantled by MOVING its nodes (never cloning) into
//! `id -> NodeSlot` maps: each slot owns a "shell" (the node with its children
//! detached) plus its parent. The ordered child ids live in `lists`. Two
//! shells compare with the derived `PartialEq`, which now covers the node's own
//! properties only, so comparing a whole tree costs one pass.

use std::collections::{HashMap, HashSet};

use jian_ops_schema::node::PenNode;
use jian_ops_schema::page::PenPage;
use jian_ops_schema::state::StateSchema;
use jian_ops_schema::{lifecycle::PageLifecycleHooks, PenDocument};

use super::node_access;
use super::report::MergeAbort;

/// Where a node sits: the document's top-level list, a page, or another node.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum ParentKey {
    Root,
    Page(String),
    Node(String),
}

/// One node with its children detached.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct NodeSlot {
    /// The node; its `children` field is `None`. Boxed because a `PenNode` is
    /// several KB and the maps would otherwise copy it on every move.
    pub shell: Box<PenNode>,
    /// Whether the `children` field was present (`Some`, possibly empty).
    pub had_children: bool,
    pub parent: ParentKey,
}

impl NodeSlot {
    /// Equal own properties (children excluded), ignoring the parent.
    pub fn same_content(&self, other: &NodeSlot) -> bool {
        self.had_children == other.had_children && self.shell == other.shell
    }
}

/// A page without its children.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PageShell {
    pub id: String,
    pub name: String,
    pub background_color: Option<String>,
    pub state: Option<StateSchema>,
    pub lifecycle: Option<PageLifecycleHooks>,
}

/// One input (or the merge result) in flat form.
pub(crate) struct SideIndex {
    /// The document minus `children`; `pages` is `None` here (see `pages`).
    pub doc: PenDocument,
    /// Whether the document had a `pages` field.
    pub pages_present: bool,
    pub pages: Vec<PageShell>,
    pub nodes: HashMap<String, NodeSlot>,
    /// Ordered child ids per container; absent means no children.
    pub lists: HashMap<ParentKey, Vec<String>>,
}

impl SideIndex {
    /// Dismantle `doc` into flat form. `side` names the input in errors.
    pub fn flatten(mut doc: PenDocument, side: &'static str) -> Result<SideIndex, MergeAbort> {
        let top = std::mem::take(&mut doc.children);
        let pages = doc.pages.take();
        let mut index = SideIndex {
            doc,
            pages_present: pages.is_some(),
            pages: Vec::new(),
            nodes: HashMap::new(),
            lists: HashMap::new(),
        };
        index.add_level(ParentKey::Root, top, side)?;
        let mut seen_pages = HashSet::new();
        for page in pages.unwrap_or_default() {
            let PenPage {
                id,
                name,
                children,
                background_color,
                state,
                lifecycle,
            } = page;
            if !seen_pages.insert(id.clone()) {
                return Err(MergeAbort::DuplicateId { side, id });
            }
            index.add_level(ParentKey::Page(id.clone()), children, side)?;
            index.pages.push(PageShell {
                id,
                name,
                background_color,
                state,
                lifecycle,
            });
        }
        Ok(index)
    }

    fn add_level(
        &mut self,
        parent: ParentKey,
        children: Vec<PenNode>,
        side: &'static str,
    ) -> Result<(), MergeAbort> {
        if children.is_empty() {
            return Ok(());
        }
        let mut ids = Vec::with_capacity(children.len());
        for mut node in children {
            let id = node_access::id(&node).to_owned();
            let detached = node_access::take_children(&mut node);
            let slot = NodeSlot {
                shell: Box::new(node),
                had_children: detached.is_some(),
                parent: parent.clone(),
            };
            if self.nodes.insert(id.clone(), slot).is_some() {
                return Err(MergeAbort::DuplicateId { side, id });
            }
            ids.push(id.clone());
            if let Some(grandchildren) = detached {
                self.add_level(ParentKey::Node(id), grandchildren, side)?;
            }
        }
        self.lists.insert(parent, ids);
        Ok(())
    }

    /// Rebuild the document: nodes are moved out of the index. Fails when a
    /// node cannot hold its children or a list names a missing node; the
    /// caller checks reachability by comparing `placed` with the node count.
    pub fn assemble(mut self) -> Result<PenDocument, MergeAbort> {
        let mut placed = 0usize;
        let expected = self.nodes.len();
        let mut doc = std::mem::replace(&mut self.doc, empty_doc());
        doc.children = build_children(&ParentKey::Root, &mut self, &mut placed)?;
        if self.pages_present || !self.pages.is_empty() {
            let shells = std::mem::take(&mut self.pages);
            let mut pages = Vec::with_capacity(shells.len());
            for shell in shells {
                let children =
                    build_children(&ParentKey::Page(shell.id.clone()), &mut self, &mut placed)?;
                pages.push(PenPage {
                    id: shell.id,
                    name: shell.name,
                    children,
                    background_color: shell.background_color,
                    state: shell.state,
                    lifecycle: shell.lifecycle,
                });
            }
            doc.pages = Some(pages);
        }
        if placed != expected {
            return Err(MergeAbort::InvalidResult(format!(
                "{} of {expected} nodes are unreachable from the document (a parent cycle or a missing parent)",
                expected - placed
            )));
        }
        Ok(doc)
    }
}

fn empty_doc() -> PenDocument {
    PenDocument {
        version: String::new(),
        name: None,
        themes: None,
        variables: None,
        pages: None,
        children: Vec::new(),
        format_version: None,
        responsive: None,
        id: None,
        app: None,
        routes: None,
        state: None,
        lifecycle: None,
        logic_modules: None,
        design_md: None,
        conversion: None,
        motion: None,
        comments: None,
    }
}

fn build_children(
    parent: &ParentKey,
    index: &mut SideIndex,
    placed: &mut usize,
) -> Result<Vec<PenNode>, MergeAbort> {
    let Some(ids) = index.lists.remove(parent) else {
        return Ok(Vec::new());
    };
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        let Some(slot) = index.nodes.remove(&id) else {
            return Err(MergeAbort::InvalidResult(format!(
                "child list names {id}, which is missing or listed twice"
            )));
        };
        *placed += 1;
        let NodeSlot {
            shell,
            had_children,
            ..
        } = slot;
        let mut shell = *shell;
        let grandchildren = build_children(&ParentKey::Node(id.clone()), index, placed)?;
        let attach = if grandchildren.is_empty() && !had_children {
            None
        } else {
            Some(grandchildren)
        };
        if !node_access::put_children(&mut shell, attach) {
            return Err(MergeAbort::InvalidResult(format!(
                "node {id} cannot hold children"
            )));
        }
        out.push(shell);
    }
    Ok(out)
}
