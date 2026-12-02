//! The optional `atMs` argument of `get_screenshot` and `export_nodes`.
//!
//! `atMs` asks "what does this design look like that many milliseconds after
//! it mounted?". The tools themselves stay unaware of it: when it is present
//! the scene they render is the one `op_preview_core::sample_motion_scene`
//! produces, otherwise it is the static scene they always used. The choice is
//! made once, when the registry is built for the call, so rendering and
//! cropping code is shared and a call without `atMs` does exactly the work it
//! did before.
//!
//! Failures are reported by the tool the client named, never by a silent
//! static frame: an invalid value is `InvalidArgument`, a sampler failure is
//! `ToolFailed`.

use std::collections::BTreeMap;

use op_editor_core::EditorState;
use op_editor_ui::layout_scene::LayoutScene;
use op_mcp::{McpTool, ToolErrorCode, ToolOutcome};

/// Largest accepted `atMs`: ten minutes covers any authored motion; a larger
/// value is almost certainly a unit mistake.
pub(crate) const MAX_AT_MS: u64 = 600_000;

const ARGUMENT: &str = "atMs";

/// Parse the optional `atMs` argument: absent or blank is `None`; anything
/// else must be a whole number of milliseconds in `0..=MAX_AT_MS`. Wire
/// values arrive as strings, so a JSON number reads as its decimal text.
pub(crate) fn parse_at_ms(arguments: &BTreeMap<String, String>) -> Result<Option<u64>, String> {
    let Some(raw) = arguments
        .get(ARGUMENT)
        .map(|value| value.trim())
        .filter(|value| !value.is_empty())
    else {
        return Ok(None);
    };
    // `u64::from_str` would also accept a leading `+`.
    let digits_only = raw.bytes().all(|byte| byte.is_ascii_digit());
    match raw.parse::<u64>() {
        Ok(at_ms) if digits_only && at_ms <= MAX_AT_MS => Ok(Some(at_ms)),
        _ => Err(format!(
            "{ARGUMENT} must be a whole number of milliseconds from 0 to {MAX_AT_MS} \
             (got '{raw}'); omit it for the static frame"
        )),
    }
}

/// The scene `design` shows `at_ms` after mount.
///
/// Time counts from the lifecycle start (mount and inView motion both start
/// at 0, `delayMs` is respected) and only motion declared in the document's
/// `animations` appears; hover and transitions are not sampled. Reduced
/// motion (the document's setting or the editor's flag) yields the stable
/// state.
pub(crate) fn sample_scene(state: &EditorState, at_ms: u64) -> Result<LayoutScene, String> {
    use jian_ops_schema::motion::MotionPreference;
    let host_motion = if state.editor_ui.reduced_motion {
        MotionPreference::Reduced
    } else {
        MotionPreference::Full
    };
    op_preview_core::sample_motion_scene(
        &state.doc,
        // Preview lays out from the document roots; the size is unused.
        (0.0, 0.0),
        &state.ui.variables.active_theme,
        state.ui.active_page_index,
        state.editor_ui.preserve_authored_geometry,
        op_pen_loader::layout_measure_backend(),
        host_motion,
        at_ms,
    )
    .map_err(|error| format!("could not sample the design at {at_ms} ms: {error}"))
}

/// Build the tool `tool_name` over the scene its call asks for.
///
/// `arguments` are the call's arguments, `None` when no call is being served
/// (discovery). `build` receives the scene — static, or sampled at `atMs` —
/// and returns the tool. A bad `atMs` or a sampler failure returns a tool
/// that reports it.
pub(super) fn scene_tool(
    state: &EditorState,
    tool_name: &'static str,
    arguments: Option<&BTreeMap<String, String>>,
    build: impl FnOnce(LayoutScene) -> Box<dyn McpTool>,
) -> Box<dyn McpTool> {
    let at_ms = match arguments.map(parse_at_ms) {
        None | Some(Ok(None)) => None,
        Some(Ok(Some(at_ms))) => Some(at_ms),
        Some(Err(message)) => {
            return refusal(tool_name, ToolErrorCode::InvalidArgument, message);
        }
    };
    let scene = match at_ms {
        None => op_pen_loader::editor_state_to_active_page_layout_scene(state),
        Some(at_ms) => match sample_scene(state, at_ms) {
            Ok(scene) => scene,
            Err(message) => return refusal(tool_name, ToolErrorCode::ToolFailed, message),
        },
    };
    build(scene)
}

/// Stand-in for a tool that cannot serve its call: answers every call with
/// one error, under the tool's own name.
struct Refusal {
    tool_name: &'static str,
    code: ToolErrorCode,
    message: String,
}

impl McpTool for Refusal {
    fn name(&self) -> &str {
        self.tool_name
    }

    fn call(&self, _args: &BTreeMap<String, String>) -> ToolOutcome {
        ToolOutcome::Err(self.code, self.message.clone())
    }
}

fn refusal(tool_name: &'static str, code: ToolErrorCode, message: String) -> Box<dyn McpTool> {
    Box::new(Refusal {
        tool_name,
        code,
        message,
    })
}

/// Wrap a tool built over the static scene so a call that names `atMs` is
/// refused instead of answered with a frame that ignores it. For hosts whose
/// registry cannot see the call's arguments (the in-app design agent).
pub(crate) struct StaticOnly<T: McpTool>(pub(crate) T);

impl<T: McpTool> McpTool for StaticOnly<T> {
    fn name(&self) -> &str {
        self.0.name()
    }

    fn call(&self, args: &BTreeMap<String, String>) -> ToolOutcome {
        if args.contains_key(ARGUMENT) {
            return ToolOutcome::Err(
                ToolErrorCode::InvalidArgument,
                format!(
                    "{ARGUMENT} is not supported here; omit it to render the static frame \
                     (it works on the MCP server's get_screenshot and export_nodes)"
                ),
            );
        }
        self.0.call(args)
    }
}

#[cfg(test)]
#[path = "motion_at_tests.rs"]
mod tests;
