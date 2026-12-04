//! `codegen_export` — deterministic code export, no model involved.
//!
//! Runs one of the pure `op-codegen` generators over a node selection and
//! returns the source text. `react-tailwind` (the default) additionally
//! returns its theme files (`app/globals.css`, `tailwind.config.ts`) as
//! separate entries so an agent or the `op codegen:export` CLI can write
//! them straight to disk. Unlike the `codegen_plan` → `codegen_assemble`
//! chunk workflow, the output is byte-identical for the same document.
//!
//! With `anchors: true` the html and react targets also write a
//! `data-op="<nodeId>"` attribute on each element they emit for a node, and
//! the result carries `anchors`: the resolved bounds of those nodes (see
//! `codegen_export_anchors`) and `manifest`: a content hash per section (see
//! `codegen_export_manifest`). With `previousManifest` as well the result is a
//! delta: only the sections that changed since that manifest. Without
//! `anchors` the output is unchanged.
//!
//! Target nodes, first match wins: `nodeIds` (anywhere in the document),
//! `pageId` (that page's roots), the live selection, the active page.

use std::collections::BTreeMap;

use jian_ops_schema::node::PenNode;
use op_codegen::{
    referenced_components, AnchoredExport, Codegen, Compose, CssVariables, Flutter, Html, React,
    ReactNative, ReactTailwind, Svelte, SwiftUi, Vue,
};
use op_editor_core::codegen::Framework;
use op_editor_core::walkers::find_node;
use op_editor_core::{EditorState, NodeId};
use serde_json::{json, Map, Value};

use super::codegen_export_anchors::resolve_anchors;
use super::codegen_export_bindings::dropped_bindings_warnings;
use super::codegen_export_manifest;
use super::{McpTool, ToolErrorCode, ToolOutcome};

/// Wire token of the variable-table-only target.
const CSS_VARIABLES: &str = "css-variables";
/// Target used when the caller names none.
const DEFAULT_TARGET: &str = "react-tailwind";

pub struct CodegenExport {
    // The whole state when anchors may be asked for (their bounds come from
    // the layout scene, which depends on the active theme), else only the
    // document in a fresh state.
    state: EditorState,
    has_layout_state: bool,
    active_page: usize,
    selection: Vec<String>,
}

/// Every wire token `codegen_export` accepts, in catalog order.
pub fn codegen_export_targets() -> Vec<&'static str> {
    Framework::ALL
        .iter()
        .map(|framework| framework.as_wire())
        .chain(std::iter::once(CSS_VARIABLES))
        .collect()
}

pub fn codegen_export_snapshot(state: &EditorState) -> CodegenExport {
    snapshot(state, true)
}

/// A snapshot for one call: only the document is cloned unless the call asks
/// for `anchors` (or its arguments are not known, as when the whole tool
/// catalog is listed). The result is the same either way.
pub fn codegen_export_snapshot_for_call(
    state: &EditorState,
    arguments: Option<&BTreeMap<String, String>>,
) -> CodegenExport {
    let anchors = arguments.is_none_or(|args| anchors_requested(args).unwrap_or(true));
    snapshot(state, anchors)
}

fn snapshot(state: &EditorState, with_layout_state: bool) -> CodegenExport {
    CodegenExport {
        state: if with_layout_state {
            state.clone()
        } else {
            EditorState::from_document(state.doc.clone())
        },
        has_layout_state: with_layout_state,
        active_page: state.ui.active_page_index,
        selection: state
            .selection
            .set
            .iter()
            .map(|id| id.as_str().to_string())
            .collect(),
    }
}

impl McpTool for CodegenExport {
    fn name(&self) -> &str {
        "codegen_export"
    }

    fn call(&self, args: &BTreeMap<String, String>) -> ToolOutcome {
        let target = args
            .get("framework")
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .unwrap_or(DEFAULT_TARGET);
        let framework = Framework::from_wire(target);
        if framework.is_none() && target != CSS_VARIABLES {
            return ToolOutcome::Err(
                ToolErrorCode::InvalidArgument,
                format!(
                    "unknown framework {target:?}; expected one of: {}",
                    codegen_export_targets().join(", ")
                ),
            );
        }
        let anchors = match anchors_requested(args) {
            Ok(anchors) => anchors,
            Err(message) => return ToolOutcome::Err(ToolErrorCode::InvalidArgument, message),
        };
        if anchors && !matches!(framework, Some(Framework::Html | Framework::React)) {
            return ToolOutcome::Err(
                ToolErrorCode::InvalidArgument,
                format!("anchors is supported for the html and react targets only, not {target:?}"),
            );
        }
        if anchors && !self.has_layout_state {
            return ToolOutcome::Err(
                ToolErrorCode::Internal,
                "this codegen_export snapshot was built without layout state, so it cannot \
                 resolve anchors"
                    .into(),
            );
        }
        let previous = match previous_manifest(args, anchors) {
            Ok(previous) => previous,
            Err(message) => return ToolOutcome::Err(ToolErrorCode::InvalidArgument, message),
        };
        let roots = match self.target_nodes(args) {
            Ok(roots) => roots,
            Err(message) => return ToolOutcome::Err(ToolErrorCode::ToolFailed, message),
        };
        let mut scoped = self.state.doc.clone();
        scoped.pages = None;
        scoped.children = roots.iter().map(|node| (*node).clone()).collect();

        let mut files = Map::new();
        // Masters of the selection's instances, exported alongside it
        // (react-tailwind only), so their bindings are dropped too.
        let mut components: Vec<PenNode> = Vec::new();
        let mut anchored: Option<AnchoredExport> = None;
        let code = match framework {
            Some(Framework::ReactTailwind) => {
                components = referenced_components(&roots, &self.state.doc);
                let generated = ReactTailwind.generate_files_with_components(&scoped, &components);
                files.insert("component.tsx".into(), json!(generated.component));
                files.insert("app/globals.css".into(), json!(generated.globals_css));
                files.insert(
                    "tailwind.config.ts".into(),
                    json!(generated.tailwind_config),
                );
                generated.to_single_file()
            }
            Some(Framework::React) if anchors => {
                let export = React.generate_anchored(&scoped);
                let code = export.code.clone();
                anchored = Some(export);
                code
            }
            Some(Framework::React) => React.generate(&scoped),
            Some(Framework::Vue) => Vue.generate(&scoped),
            Some(Framework::Svelte) => Svelte.generate(&scoped),
            Some(Framework::Html) if anchors => {
                let export = Html.generate_anchored(&scoped);
                let code = export.code.clone();
                anchored = Some(export);
                code
            }
            Some(Framework::Html) => Html.generate(&scoped),
            Some(Framework::Flutter) => Flutter.generate(&scoped),
            Some(Framework::SwiftUi) => SwiftUi.generate(&scoped),
            Some(Framework::Compose) => Compose.generate(&scoped),
            Some(Framework::ReactNative) => ReactNative.generate(&scoped),
            None => CssVariables.generate(&scoped),
        };
        if files.is_empty() {
            files.insert(format!("component.{}", extension(framework)), json!(code));
        }
        let mut out = json!({
            "framework": target,
            "nodeCount": roots.len(),
            "code": code,
            "files": Value::Object(files),
        });
        // The variable table has no node code, so there is nothing to drop.
        let mut warnings = Vec::new();
        if framework.is_some() {
            let exported: Vec<&PenNode> = roots.iter().copied().chain(&components).collect();
            warnings = dropped_bindings_warnings(&exported);
        }
        if let Some(export) = &anchored {
            let resolved = resolve_anchors(&self.state, &roots, &export.anchors);
            out["anchors"] = Value::Array(resolved.entries);
            warnings.extend(resolved.warnings);
            let (manifest, duplicates) = codegen_export_manifest::build(export);
            out["manifest"] = manifest.to_json();
            warnings.extend(duplicates);
            if let Some(previous) = &previous {
                manifest.diff(previous).write(&mut out, export);
            }
        }
        if !warnings.is_empty() {
            out["warnings"] = json!(warnings);
        }
        ToolOutcome::OkJson(out.to_string())
    }
}

impl CodegenExport {
    fn pages(&self) -> Vec<(&str, &[PenNode])> {
        match self.state.doc.pages.as_deref() {
            Some(pages) if !pages.is_empty() => pages
                .iter()
                .map(|page| (page.id.as_str(), page.children.as_slice()))
                .collect(),
            _ => vec![("0", self.state.doc.children.as_slice())],
        }
    }

    fn find_anywhere(&self, id: &str) -> Option<&PenNode> {
        let id = NodeId::new_opt(id)?;
        self.pages()
            .into_iter()
            .find_map(|(_, roots)| find_node(roots, &id))
    }

    fn target_nodes(&self, args: &BTreeMap<String, String>) -> Result<Vec<&PenNode>, String> {
        if let Some(raw) = args.get("nodeIds").filter(|raw| !raw.trim().is_empty()) {
            let ids = parse_ids(raw)?;
            let mut nodes = Vec::with_capacity(ids.len());
            for id in &ids {
                nodes.push(
                    self.find_anywhere(id)
                        .ok_or_else(|| format!("node not found: {id}"))?,
                );
            }
            return Ok(nodes);
        }
        let pages = self.pages();
        if let Some(page_id) = args.get("pageId").filter(|p| !p.is_empty()) {
            let (_, roots) = pages
                .iter()
                .find(|(id, _)| id == page_id)
                .ok_or_else(|| format!("page not found: {page_id}"))?;
            return non_empty(roots.iter().collect());
        }
        let selected: Vec<&PenNode> = self
            .selection
            .iter()
            .filter_map(|id| self.find_anywhere(id))
            .collect();
        if !selected.is_empty() {
            return Ok(selected);
        }
        let index = self.active_page.min(pages.len().saturating_sub(1));
        non_empty(pages[index].1.iter().collect())
    }
}

/// The `anchors` argument: absent, `false` and `0` are off, `true` and `1` on.
fn anchors_requested(args: &BTreeMap<String, String>) -> Result<bool, String> {
    match args.get("anchors").map(|raw| raw.trim()) {
        None | Some("" | "false" | "0") => Ok(false),
        Some("true" | "1") => Ok(true),
        Some(other) => Err(format!("anchors must be true or false, got {other:?}")),
    }
}

/// The `previousManifest` argument, parsed. It is a delta against an earlier
/// anchored export, so it needs `anchors`. Absent or blank means no delta.
fn previous_manifest(
    args: &BTreeMap<String, String>,
    anchors: bool,
) -> Result<Option<codegen_export_manifest::Previous>, String> {
    let Some(raw) = args
        .get("previousManifest")
        .map(|raw| raw.trim())
        .filter(|raw| !raw.is_empty())
    else {
        return Ok(None);
    };
    if !anchors {
        return Err("previousManifest needs anchors: true".into());
    }
    codegen_export_manifest::parse_previous(raw).map(Some)
}

fn non_empty(nodes: Vec<&PenNode>) -> Result<Vec<&PenNode>, String> {
    if nodes.is_empty() {
        Err("nothing to export: the target page is empty".into())
    } else {
        Ok(nodes)
    }
}

/// `nodeIds` as a JSON string array or a comma-separated list.
fn parse_ids(raw: &str) -> Result<Vec<String>, String> {
    let raw = raw.trim();
    if raw.starts_with('[') {
        return serde_json::from_str::<Vec<String>>(raw)
            .map_err(|e| format!("nodeIds must be a JSON string array: {e}"));
    }
    Ok(raw
        .split(',')
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(str::to_string)
        .collect())
}

fn extension(framework: Option<Framework>) -> &'static str {
    match framework {
        Some(Framework::React | Framework::ReactTailwind | Framework::ReactNative) => "tsx",
        Some(Framework::Vue) => "vue",
        Some(Framework::Svelte) => "svelte",
        Some(Framework::Html) => "html",
        Some(Framework::Flutter) => "dart",
        Some(Framework::SwiftUi) => "swift",
        Some(Framework::Compose) => "kt",
        None => "css",
    }
}
