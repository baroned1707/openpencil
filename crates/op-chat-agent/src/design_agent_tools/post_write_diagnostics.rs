//! The feedback a design write hands back to whoever made it.
//!
//! One function, [`post_write_diagnostics`], turns the detect-only quality scans
//! into the JSON keys the in-app design agent has always received after a
//! `batch_design` (`layoutIssues`, `iconIssues`, `fontIssues`,
//! `structureIssues`, `unnamedNodes` (MCP only), `contrastIssues`, `contrastUncertain` (text over an image,
//! gradient, translucent or unresolved backdrop: neither pass nor fail),
//! `shellsRemaining`, `intentQuestions`, `variableIssues`,
//! `imageSlots`, `navIssues`, plus the `*Hint` sentences). The in-app wrapper
//! (`execute_design_tool_with_root_seed_guard`) and the MCP write path
//! (`op-host-services/src/mcp_serve/write_diagnostics.rs`) both call it, so an
//! external agent sees exactly what the built-in one sees.
//!
//! The MCP caller passes [`MCP_FEEDBACK_CAPS`]: a bounded number of short
//! lines per key and a byte budget for the whole appendix, because the result
//! rides inside an external agent's context window. The in-app loop passes the
//! looser [`IN_APP_FEEDBACK_CAPS`]: its context window is just as finite (every
//! batch result is re-sent on every later turn), but it sees more lines per key.
//! Caps only shape what the MODEL sees: the loop's completion gate
//! (`loop_blocker_ledger::detect_blockers`) recomputes its blockers from the
//! live document, never from this feedback.

use serde_json::{json, Map, Value};

use std::rc::Rc;

use op_orchestrator::layout_memo::{self, LiveState};
use op_orchestrator::work_budget::{self, Budget, FEEDBACK_BUDGET};

use super::contrast_scan::ContrastUncertain;
use super::font_issues::{scan_font_issues, FontKnowledge};
use super::quality_scans::{contrast_hint, ContrastIssue};
use super::scan_stages::ScanStages;
use super::unnamed_nodes::{scan_unnamed_nodes, NodeNameSnapshot};
use super::*;

/// Facts only the in-app wrapper knows: what its own repair passes just did
/// and the root-seed guard's hint. Empty for the MCP path.
#[derive(Debug, Default)]
pub struct PostWriteExtras {
    /// Appended to `structureIssues` after the scans' own lines.
    pub structure_notes: Vec<String>,
    /// Folded into `layoutHint`.
    pub root_seed_hint: Option<String>,
    /// `renamed: from -> to` lines for glyph names the write path corrected
    /// (`IconRename::note`). Listed first under `iconIssues`.
    pub icon_notes: Vec<String>,
    /// Page names as they stood before the write. Present only on the
    /// external MCP path: it switches on `unnamedNodes` (nodes this write
    /// created without a `name`). Absent: the scan is skipped.
    pub name_snapshot: Option<NodeNameSnapshot>,
}

/// Bounds for feedback that is appended to an external agent's tool result.
#[derive(Debug, Clone, Copy)]
pub struct FeedbackCaps {
    /// At most this many items under any one key.
    pub max_items: usize,
    /// Each item (one line) is cut to this many characters.
    pub max_item_chars: usize,
    /// The whole appendix, serialized, stays within this many bytes.
    pub max_total_bytes: usize,
    /// `contrastIssues` as one short line each (external agents), or as the
    /// structured objects (nodeId, fg, bg, ratio, target) the in-app loop
    /// reads, capped in count only.
    pub contrast_as_lines: bool,
}

/// The caps every external MCP write result is held to.
pub const MCP_FEEDBACK_CAPS: FeedbackCaps = FeedbackCaps {
    max_items: 12,
    max_item_chars: 240,
    max_total_bytes: 4096,
    contrast_as_lines: true,
};

/// The caps the in-app design loop's write results are held to: looser than
/// [`MCP_FEEDBACK_CAPS`] (20 lines per key, 8 KB) because the loop repairs
/// from these lines, but bounded, because every batch result rides in the
/// conversation of all later turns.
pub const IN_APP_FEEDBACK_CAPS: FeedbackCaps = FeedbackCaps {
    max_items: 20,
    max_item_chars: 400,
    max_total_bytes: 8192,
    contrast_as_lines: false,
};

/// Keys whose value is a list of items, in the order the envelope lists them.
pub(crate) const LIST_KEYS: [&str; 11] = [
    "layoutIssues",
    "iconIssues",
    "fontIssues",
    "structureIssues",
    "intentQuestions",
    "variableIssues",
    "imageSlots",
    "contrastIssues",
    "contrastUncertain",
    "navIssues",
    "unnamedNodes",
];

/// Marker added when a cap dropped anything.
const TRUNCATED_KEY: &str = "diagnosticsTruncated";

/// Run the detect-only scans on the active page of `state` and return the JSON
/// keys to merge into a write result. The map is empty when the page is clean.
///
/// The scans run under a [`FEEDBACK_BUDGET`] (8 s): a stage the budget cuts
/// short is named in `diagnosticsSkipped` (only present when non-empty) and
/// the rest of the feedback is returned as usual. A page that is scanned in
/// time returns the same bytes as before.
///
/// `state` must already carry the write and any repair passes the caller runs;
/// this function reads it and never mutates it.
pub fn post_write_diagnostics(
    state: &EditorState,
    extras: PostWriteExtras,
    caps: Option<&FeedbackCaps>,
) -> Map<String, Value> {
    // A budget the caller already installed (a test, or a host that bounds
    // the whole request) wins over the default one.
    let budget = work_budget::current().unwrap_or_else(|| Rc::new(Budget::new(FEEDBACK_BUDGET)));
    post_write_diagnostics_with_budget(state, extras, caps, &budget)
}

/// [`post_write_diagnostics`] under an explicit budget (tests inject a clock).
pub fn post_write_diagnostics_with_budget(
    state: &EditorState,
    extras: PostWriteExtras,
    caps: Option<&FeedbackCaps>,
    budget: &Rc<Budget>,
) -> Map<String, Value> {
    work_budget::with_budget(budget, || {
        // One layout scene serves every scan: the state is only read here.
        layout_memo::with_layout_memo(LiveState::of(state), || {
            post_write_diagnostics_scans(state, extras, caps)
        })
    })
}

fn post_write_diagnostics_scans(
    state: &EditorState,
    extras: PostWriteExtras,
    caps: Option<&FeedbackCaps>,
) -> Map<String, Value> {
    let (report, mut skipped) = collect_design_quality_staged(state, usize::MAX);
    let mut layout_issues = report.geometry_issues;
    layout_issues.extend(report.layout_issues);
    let mut structure_issues = report.structure_issues;
    structure_issues.extend(extras.structure_notes);
    // Names the host already corrected are news, not a to-do: only the
    // unresolved lines earn the "fix each icon" hint.
    let unresolved_icon_issues = report.icon_issues.clone();
    let mut icon_issues = extras.icon_notes;
    icon_issues.extend(report.icon_issues);
    let mut font_issues = {
        let mut stages = ScanStages::new(state.active_children());
        let found = stages.run("font", || {
            scan_font_issues(state.active_children(), &FontKnowledge::from_state(state))
        });
        skipped.extend(stages.into_notes());
        found
    };
    let mut intent_questions = report.intent_questions;
    let mut variable_issues = report.variable_issues;
    let mut image_slots = report.image_slots;
    let mut nav_issues = report.nav_issues;
    let mut unnamed_nodes = extras
        .name_snapshot
        .as_ref()
        .map(|before| scan_unnamed_nodes(state, before))
        .unwrap_or_default();
    let mut empty_shells = report.empty_shells;
    let contrast_issues = report.contrast_issues;
    let contrast_uncertain = report.contrast_uncertain;
    let root_seed_hint = extras.root_seed_hint;

    let mut out = Map::new();
    if layout_issues.is_empty()
        && structure_issues.is_empty()
        && contrast_issues.is_empty()
        && contrast_uncertain.is_empty()
        && icon_issues.is_empty()
        && font_issues.is_empty()
        && empty_shells.is_empty()
        && intent_questions.is_empty()
        && variable_issues.is_empty()
        && image_slots.is_empty()
        && nav_issues.is_empty()
        && unnamed_nodes.is_empty()
        && root_seed_hint.is_none()
        && skipped.is_empty()
    {
        return out;
    }

    // Hints are worded from the full lists, before any cap shortens them.
    let mut hints = hints(
        &layout_issues,
        &unresolved_icon_issues,
        &intent_questions,
        &variable_issues,
        &image_slots,
        &nav_issues,
        root_seed_hint,
    );
    if !unnamed_nodes.is_empty() {
        hints.push(
            "unnamedNodes: name these nodes so the layer tree reads (a \"name\" field on insert, or U(id, {\"name\":\"Hero\"}) / update_node)."
                .to_string(),
        );
    }
    let contrast_hint_text = (!contrast_issues.is_empty()).then(|| contrast_hint(&contrast_issues));

    let mut truncated = false;
    let mut contrast_value = json!(contrast_issues);
    let mut uncertain_value = json!(contrast_uncertain);
    if let Some(caps) = caps {
        for list in [
            &mut layout_issues,
            &mut icon_issues,
            &mut font_issues,
            &mut structure_issues,
            &mut intent_questions,
            &mut variable_issues,
            &mut image_slots,
            &mut nav_issues,
            &mut empty_shells,
            &mut unnamed_nodes,
        ] {
            truncated |= cap_lines(list, caps);
        }
        if caps.contrast_as_lines {
            let mut lines: Vec<String> = contrast_issues.iter().map(contrast_line).collect();
            truncated |= cap_lines(&mut lines, caps);
            contrast_value = json!(lines);
            let mut uncertain_lines: Vec<String> =
                contrast_uncertain.iter().map(uncertain_line).collect();
            truncated |= cap_lines(&mut uncertain_lines, caps);
            uncertain_value = json!(uncertain_lines);
        } else {
            truncated |= contrast_issues.len() > caps.max_items;
            contrast_value = json!(&contrast_issues[..contrast_issues.len().min(caps.max_items)]);
            truncated |= contrast_uncertain.len() > caps.max_items;
            uncertain_value =
                json!(&contrast_uncertain[..contrast_uncertain.len().min(caps.max_items)]);
        }
    }

    let mut insert_list = |key: &str, items: Vec<String>| {
        if !items.is_empty() {
            out.insert(key.into(), json!(items));
        }
    };
    insert_list("layoutIssues", layout_issues);
    insert_list("iconIssues", icon_issues);
    insert_list("fontIssues", font_issues);
    insert_list("structureIssues", structure_issues);
    insert_list("intentQuestions", intent_questions);
    insert_list("variableIssues", variable_issues);
    insert_list("imageSlots", image_slots);
    if !empty_shells.is_empty() {
        out.insert(
            "shellsRemaining".into(),
            json!(format!(
                "{} - fill each in its own batch; NEVER end the design while any shell is empty (D() a shell you decided against)",
                empty_shells.join(", ")
            )),
        );
    }
    if let Some(hint) = contrast_hint_text {
        out.insert("contrastHint".into(), json!(hint));
        out.insert("contrastIssues".into(), contrast_value);
    }
    if !contrast_uncertain.is_empty() {
        out.insert("contrastUncertain".into(), uncertain_value);
    }
    if !nav_issues.is_empty() {
        out.insert("navIssues".into(), json!(nav_issues));
    }
    if !unnamed_nodes.is_empty() {
        out.insert("unnamedNodes".into(), json!(unnamed_nodes));
    }
    if !hints.is_empty() {
        out.insert("layoutHint".into(), json!(hints.join(" ")));
    }
    if !skipped.is_empty() {
        out.insert("diagnosticsSkipped".into(), json!(skipped));
    }
    if let Some(caps) = caps {
        truncated |= fit_total_bytes(&mut out, caps.max_total_bytes);
        if truncated {
            out.insert(TRUNCATED_KEY.into(), json!(true));
        }
    }
    out
}

fn hints(
    layout_issues: &[String],
    icon_issues: &[String],
    intent_questions: &[String],
    variable_issues: &[String],
    image_slots: &[String],
    nav_issues: &[String],
    root_seed_hint: Option<String>,
) -> Vec<String> {
    let mut hints = Vec::new();
    if !layout_issues.is_empty() {
        hints.push(
            "The resolved layout has the issues above. Fix them with a follow-up batch_design before building the next section."
                .to_string(),
        );
    }
    if !icon_issues.is_empty() {
        hints.push(
            "iconIssues: every icon listed renders as a fallback dot. Fix each with U(id, {\"iconFontName\":\"<glyph>\"}) using a real lucide glyph name (home/search/heart/compass/...)."
                .to_string(),
        );
    }
    if !intent_questions.is_empty() {
        hints.push(
            "intentQuestions are ambiguous: inspect the named nodes and choose explicitly. Do not assume the finalizer will move, resize, delete, or recolor them."
                .to_string(),
        );
    }
    if !variable_issues.is_empty() {
        hints.push(
            "variableIssues name broken references. Replace them deliberately with a token returned by get_variables or a concrete value; nearby colours are not sufficient evidence."
                .to_string(),
        );
    }
    if !image_slots.is_empty() {
        hints.push(
            "imageSlots lists unresolved media slots. Resolve them before continuing: default G requires the exact EMPTY slot id, never its row/card container; if an image is already a direct sibling, use M(imageId, slotId) only when explicit parent/slot hierarchy assigns it there. Do not decide from image subject, aesthetics, or perceived quality."
                .to_string(),
        );
    }
    if !nav_issues.is_empty() {
        hints.push(
            "navIssues: this is a multi-screen app - the listed nav tabs are not wired to switch screens yet. Bind each one's events.onTap exactly as shown; do not guess a different destination."
                .to_string(),
        );
    }
    if let Some(hint) = root_seed_hint {
        hints.push(hint);
    }
    hints
}

/// One contrast finding as a single short line (external callers only).
fn contrast_line(issue: &ContrastIssue) -> String {
    let name = issue
        .node_name
        .as_deref()
        .map(|name| format!(" '{name}'"))
        .unwrap_or_default();
    format!(
        "node {}{name}: contrast {:.1}:1 ({} on {}), needs {}:1",
        issue.node_id, issue.ratio, issue.fg, issue.bg, issue.target
    )
}

/// One uncertain-backdrop finding as a single short line (external callers
/// only): the node, the start of its text, why it is uncertain, what to do.
fn uncertain_line(entry: &ContrastUncertain) -> String {
    format!(
        "node {} \"{}\": backdrop is {} - {}",
        entry.node_id, entry.text, entry.reason, entry.advice
    )
}

/// Keep at most `caps.max_items` lines, each at most `caps.max_item_chars`
/// characters (cut on a char boundary, `...` marks the cut). Returns whether
/// anything was dropped or cut.
pub(super) fn cap_lines(lines: &mut Vec<String>, caps: &FeedbackCaps) -> bool {
    let mut cut = lines.len() > caps.max_items;
    lines.truncate(caps.max_items);
    for line in lines.iter_mut() {
        if line.chars().count() > caps.max_item_chars {
            let keep = caps.max_item_chars.saturating_sub(3);
            let end = line
                .char_indices()
                .nth(keep)
                .map_or(line.len(), |(index, _)| index);
            line.truncate(end);
            line.push_str("...");
            cut = true;
        }
    }
    cut
}

/// Shrink `map` until it serializes within `max_bytes`: hints first, then the
/// shell sentence, then the last item of the longest list, one at a time.
/// Returns whether anything was dropped. Deterministic: ties go to the key
/// that comes first in [`LIST_KEYS`].
fn fit_total_bytes(map: &mut Map<String, Value>, max_bytes: usize) -> bool {
    let size = |map: &Map<String, Value>| Value::Object(map.clone()).to_string().len();
    let mut dropped = false;
    while size(map) > max_bytes {
        dropped = true;
        // Naming nags are the least urgent line: shrink them to one before the
        // hints that explain every other key are dropped.
        let trimmed = map
            .get_mut("unnamedNodes")
            .and_then(Value::as_array_mut)
            .is_some_and(|items| items.len() > 1 && items.pop().is_some());
        if trimmed {
            continue;
        }
        let hint_key = ["layoutHint", "contrastHint", "shellsRemaining"]
            .into_iter()
            .find(|key| map.contains_key(*key));
        if let Some(key) = hint_key {
            map.remove(key);
            continue;
        }
        let longest = LIST_KEYS
            .iter()
            .filter_map(|key| {
                let len = map.get(*key)?.as_array()?.len();
                (len > 0).then_some((len, *key))
            })
            .fold(None::<(usize, &str)>, |best, candidate| match best {
                Some((len, _)) if len >= candidate.0 => best,
                _ => Some(candidate),
            });
        let Some((_, key)) = longest else {
            break;
        };
        let emptied = map
            .get_mut(key)
            .and_then(Value::as_array_mut)
            .is_some_and(|items| {
                items.pop();
                items.is_empty()
            });
        if emptied {
            map.remove(key);
        }
    }
    dropped
}
