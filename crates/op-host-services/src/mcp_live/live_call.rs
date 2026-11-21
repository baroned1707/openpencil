//! One state-touching MCP request on the live server, from "which document is
//! this about?" to the response.
//!
//! Split out of `connection.rs`. The steps, in order:
//!
//! 1. take the addressing arguments (`documentId`, `operationId`) off the body
//!    so no tool ever sees them, and check the optional `Mcp-Param-DocumentId`
//!    header against the body;
//! 2. refuse a tool the endpoint's profile does not offer (before anything
//!    reaches the UI thread), and answer everything that is not a heavy call
//!    (`tools/list`, notifications, `list_documents`) without a gate;
//!    a heavy call is admitted to the in-flight registry (`in_flight`), which
//!    caps how many exist and how many wait on one document;
//! 3. confine every path-bearing argument to the folders the agent may use
//!    (`path_policy`), then answer `list_documents` and `filePath` calls, which
//!    belong to no open document;
//! 4. resolve the document (`document_target`), take ITS gate within the
//!    request's budget (`gate_wait`; a client that left meanwhile is dropped),
//!    replay a retried `operationId`, then run the call against that document;
//! 5. remember the response of a successful write under its `operationId`, or
//!    that its outcome is in doubt (a started write the UI thread never
//!    answered); a write that never ran is not remembered.

use op_mcp::{ToolCall, ToolResponse};

use super::document_gates::acquire_gate;
use super::in_flight::{Admission, Slot};
use super::in_flight_report::listings_json_with_activity;
use super::operation_log::{replay_response, CallFingerprint, Lookup};
use super::peer_liveness::PeerLiveness;
use super::*;
use crate::mcp_serve::document_address::{
    check_document_header, header_mismatch_body, split_address, tool_error_response, CallAddress,
    LiveRoute,
};
use crate::mcp_serve::tool_catalog::McpToolCatalog;
use crate::mcp_serve::tool_profile::{tool_writes, McpAccessProfile};
use document_target::resolve_document;

/// What every step of a heavy call shares.
struct CallContext<'a> {
    /// The call's place in the in-flight registry.
    heavy: &'a Admission<'a>,
    /// Whether the client is still connected.
    peer: &'a dyn PeerLiveness,
    /// When the wait for a document's turn (or the file lock) ends.
    gate_deadline: std::time::Instant,
    req_tx: &'a UiSender,
    wake_ui: &'a UiWake,
    documents: &'a LiveDocuments,
    admission: &'a LiveAdmission,
    profile: McpAccessProfile,
    route: LiveRoute,
    /// The body with `documentId` / `operationId` already removed.
    body: &'a str,
    address: &'a CallAddress,
    /// The request parsed as a tool call.
    tool_call: Option<&'a ToolCall>,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn serve_call<S: std::io::Write>(
    stream: &mut S,
    peer: &dyn PeerLiveness,
    req: &crate::mcp_serve::HttpRequest,
    route: LiveRoute,
    profile: McpAccessProfile,
    req_tx: &UiSender,
    wake_ui: &UiWake,
    documents: &LiveDocuments,
    admission: &LiveAdmission,
) -> Result<(), McpLiveError> {
    // One budget for the whole wait on a turn, started the moment the request
    // is understood: nothing below may wait on a gate without it.
    let gate_deadline = req_tx.timing().gate_deadline();
    let (address, body) = split_address(&req.body);
    if let Err(mismatch) = check_document_header(
        req.mcp_param_document_id.as_deref(),
        address.document_id.as_deref(),
    ) {
        return write_http(
            stream,
            "400 Bad Request",
            &header_mismatch_body(&req.body, &mismatch),
        );
    }
    let body: &str = &body;
    let parsed = op_mcp::parse_tool_call(body.trim());
    // MCP method names contain a `/` (`tools/list`); tool names never do, and
    // the legacy direct shape parses a method as if it were a tool.
    let tool_call = parsed.as_ref().filter(|call| !call.tool.contains('/'));
    if let Some(call) = tool_call {
        if let Some(refusal) = profile.refuse_call(&call.tool, &call.arguments) {
            let message = refusal.message(&call.tool);
            if let Some(response) = tool_error_response(body, message) {
                return write_json_rpc_response(stream, &response);
            }
        }
    }
    // Only a tool call other than `list_documents` is heavy: it takes a turn
    // on a document. Every other request answers from cheap shared state
    // with no gate and no permit, so it cannot be starved by a busy document.
    let heavy_call = tool_call.filter(|call| call.tool != "list_documents");
    let result = match heavy_call {
        None => serve_without_gate(
            body,
            tool_call,
            parsed
                .as_ref()
                .is_some_and(|call| call.tool == "tools/list"),
            route,
            profile,
            req_tx,
            wake_ui,
            documents,
        ),
        Some(call) => match documents.in_flight().begin(&call.tool, req_tx.timing()) {
            Err(refusal) => Err(refusal),
            Ok(heavy) => {
                let context = CallContext {
                    heavy: &heavy,
                    peer,
                    gate_deadline,
                    req_tx,
                    wake_ui,
                    documents,
                    admission,
                    profile,
                    route,
                    body,
                    address: &address,
                    tool_call,
                };
                let result = run_call(&context);
                heavy.set_outcome(match &result {
                    Ok(response) if crate::mcp_serve::mcp_response_succeeded(response) => "ok",
                    Ok(_) => "tool-error",
                    Err(McpLiveError::DocumentBusy(_)) => "busy",
                    Err(McpLiveError::ClientGone) => "dropped",
                    Err(_) => "error",
                });
                result
            }
        },
    };
    let response = match result {
        Ok(response) => response,
        // The client closed its connection: there is nobody to answer.
        Err(McpLiveError::ClientGone) => return Ok(()),
        Err(error) if error.is_tool_error() => tool_error_envelope(body, &error).ok_or(error)?,
        Err(error) => return Err(error),
    };
    write_json_rpc_response(stream, &response)
}

/// The `isError` envelope of `error`. Its text leads with `[DocumentBusy]`
/// where the error has its own wire code and `[ToolFailed]` otherwise.
fn tool_error_envelope(body: &str, error: &McpLiveError) -> Option<String> {
    let message = error.to_string();
    let response = tool_error_response(body, message.clone())?;
    let Some(code) = error.wire_code() else {
        return Some(response);
    };
    let mut value: serde_json::Value = serde_json::from_str(&response).ok()?;
    *value.pointer_mut("/result/content/0/text")? =
        serde_json::Value::String(format!("Error: [{code}] {message}"));
    Some(value.to_string())
}

/// Requests that are no heavy call: `list_documents` and every other
/// non-tool method (`tools/list`, `notifications/*`, `resources/*`, ...).
/// None of them takes a gate, a permit or a document snapshot, so a document
/// stuck in a long tool call cannot delay them.
#[allow(clippy::too_many_arguments)]
fn serve_without_gate(
    body: &str,
    tool_call: Option<&ToolCall>,
    lists_tools: bool,
    route: LiveRoute,
    profile: McpAccessProfile,
    req_tx: &UiSender,
    wake_ui: &UiWake,
    documents: &LiveDocuments,
) -> Result<String, McpLiveError> {
    if let Some(call) = tool_call {
        let open = request_documents(req_tx, wake_ui)?;
        let activity = documents.in_flight().summary(req_tx.timing().now());
        return Ok(op_mcp::tool_response_to_json(&ToolResponse::Ok {
            id: call.id.clone(),
            result: Default::default(),
            command: None,
            json: Some(listings_json_with_activity(&open, &activity)),
            image: None,
        }));
    }
    // A notification gets no answer and needs no registry.
    if is_notification(body) {
        return Ok(String::new());
    }
    // The catalog depends on the document only through the UI kits it holds
    // (`insert_<component>` tools); the built-in ones are in a fresh state.
    // A kit a user imported into one document is not listed (it stays
    // callable), which is what keeps this answer independent of any document.
    let mut state = EditorState::new();
    let response = crate::mcp_serve::process_message_with_applier_profiled(
        &mut state,
        body,
        profile,
        |_, _, _| false,
    )?
    .unwrap_or_default();
    if route.document.is_none() && lists_tools {
        return Ok(addressing_schema::annotate_tools_list(&response));
    }
    Ok(response)
}

/// Whether the JSON-RPC method is a `notifications/*` one.
fn is_notification(body: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(body.trim())
        .ok()
        .and_then(|value| {
            value
                .get("method")?
                .as_str()
                .map(|m| m.starts_with("notifications/"))
        })
        .unwrap_or(false)
}

fn run_call(context: &CallContext) -> Result<String, McpLiveError> {
    if let Some(call) = context.tool_call {
        // `save_document { filePath }` naming the addressed document's OWN
        // file is the in-place save. It is tried before the path policy,
        // which would refuse that path as "open in an editor tab"; any other
        // path (answered `None`) goes through the policy below untouched.
        if let Some(response) = serve_own_path_save(context, call)? {
            return Ok(response);
        }
        if has_path_argument(call) {
            // A file on disk is read, edited and written back: serialize those
            // calls (they belong to no open document), keep every path inside
            // the folders the agent may use, and refuse a file the editor has
            // open.
            let _files = context.documents.acquire_files(
                context.heavy,
                context.req_tx.timing(),
                context.gate_deadline,
                context.peer,
            )?;
            let open = request_documents(context.req_tx, context.wake_ui)?;
            path_policy::vet_call(call, &open, &context.admission.extra_roots())?;
            if names_a_file(call) {
                let open_paths: Vec<std::path::PathBuf> = open
                    .into_iter()
                    .filter_map(|listing| listing.path)
                    .collect();
                if let Some(response) =
                    crate::mcp_serve::file_path::process_message_for_file_path_arg(
                        None,
                        &open_paths,
                        context.body,
                        context.profile,
                    )?
                {
                    return Ok(response);
                }
            }
        }
    }
    let document = resolve_document(
        context.route.document,
        context.address.document_id.as_deref(),
        context.req_tx,
        context.wake_ui,
    )?;
    let result = run_in_document(context, document);
    if matches!(result, Err(McpLiveError::UnknownDocument { .. })) {
        context.documents.forget(document);
    }
    result
}

/// The call runs under its document's gate: other documents' calls proceed,
/// this document's wait.
fn run_in_document(context: &CallContext, document: DocumentId) -> Result<String, McpLiveError> {
    // `save_document` is classified a Read (it leaves the document alone),
    // but its in-place form writes the file: a retried `operationId` must
    // save once.
    let remembered = context.tool_call.is_some_and(|call| {
        tool_writes(&call.tool) || crate::save_in_place::is_in_place_save_call(call)
    });
    let answer = run_gated(context, document, remembered, |context| {
        Ok(Some(dispatch(context, document)?))
    })?;
    // The call above always answers; `None` is only the own-path claim's
    // "not mine".
    answer.ok_or(McpLiveError::DocumentChanged)
}

/// `save_document { filePath }` where `filePath` is the addressed document's
/// own file, saved in place under the document's gate with the same
/// `operationId` replay as the filePath-less save. `Ok(None)`: the call is
/// something else, the document cannot be resolved (the normal path reports
/// that, in its own order) or the path is not the document's file.
fn serve_own_path_save(
    context: &CallContext,
    call: &ToolCall,
) -> Result<Option<String>, McpLiveError> {
    if crate::save_in_place::own_path_claim(call).is_none() {
        return Ok(None);
    }
    let Ok(document) = resolve_document(
        context.route.document,
        context.address.document_id.as_deref(),
        context.req_tx,
        context.wake_ui,
    ) else {
        return Ok(None);
    };
    // Routing only: a call whose path is not this document's file (the usual
    // copy) must not enter the gate or the operation log, or a stalled UI
    // thread could answer it differently from before. The UI thread decides
    // again, on the live binding, before anything is saved.
    let names_own_file = request_documents(context.req_tx, context.wake_ui)
        .ok()
        .and_then(|open| open.into_iter().find(|listing| listing.id == document))
        .and_then(|listing| listing.path)
        .zip(crate::save_in_place::own_path_claim(call))
        .is_some_and(|(own, claimed)| path_policy::names_open_file(claimed, &own));
    if !names_own_file {
        return Ok(None);
    }
    let result = run_gated(context, document, true, |context| {
        save_in_place_route::serve_own_path(
            context.body,
            context.profile,
            document,
            context.req_tx,
            context.wake_ui,
        )
    });
    if matches!(result, Err(McpLiveError::UnknownDocument { .. })) {
        context.documents.forget(document);
    }
    result
}

/// Run `run` under `document`'s gate. When `remembered` and the call carries
/// an `operationId`, a retry replays the first answer instead of running
/// again, and an applied call's answer is recorded. `run` answers `None` when
/// it did not take the call: nothing is recorded and the caller carries on.
fn run_gated(
    context: &CallContext,
    document: DocumentId,
    remembered: bool,
    run: impl FnOnce(&CallContext) -> Result<Option<String>, McpLiveError>,
) -> Result<Option<String>, McpLiveError> {
    let gate = context.documents.gate(document);
    let timing = context.req_tx.timing();
    let label = context.req_tx.label_of(document);
    let mut log = acquire_gate(
        &gate,
        context.heavy,
        document,
        &label,
        timing,
        context.gate_deadline,
        context.peer,
    )?;
    // The turn can come long after the request arrived. A client that left in
    // the meantime has already given up (and usually sent the call again):
    // running its copy would do the work twice, or land a write minutes late.
    if !context.peer.peer_open() {
        context
            .heavy
            .log_dropped(Slot::Document(document), std::time::Duration::ZERO);
        return Err(McpLiveError::ClientGone);
    }
    let operation = context
        .tool_call
        .filter(|_| remembered)
        .zip(context.address.operation_id.as_deref())
        .map(|(call, operation_id)| {
            (
                call,
                operation_id,
                CallFingerprint::of(&call.tool, &call.arguments),
            )
        });
    if let Some((call, operation_id, fingerprint)) = &operation {
        match log.lookup(operation_id, *fingerprint, timing.now()) {
            Lookup::Replay(stored) => return Ok(Some(replay_response(&stored, &call.id))),
            // The first attempt may have landed: refuse rather than apply twice.
            Lookup::InDoubt => return Err(McpLiveError::OutcomeUnknown),
            Lookup::Conflict => {
                return Err(McpLiveError::OperationIdConflict {
                    operation_id: operation_id.to_string(),
                })
            }
            Lookup::Miss => {}
        }
    }
    let response = match run(context) {
        Ok(Some(response)) => response,
        Ok(None) => return Ok(None),
        Err(McpLiveError::OutcomeUnknown) => {
            // Recorded while this document's gate is still held, so a retry
            // cannot slip in between the doubt and its record.
            if let Some((_, operation_id, fingerprint)) = &operation {
                log.record_in_doubt(operation_id, *fingerprint, timing.now());
            }
            return Err(McpLiveError::OutcomeUnknown);
        }
        Err(error) => return Err(error),
    };
    // Only an applied call is remembered. A refused or cancelled one (the UI
    // thread was busy: `HostBusy`) ran nothing, so its id stays free.
    if let Some((_, operation_id, fingerprint)) = &operation {
        if crate::mcp_serve::mcp_response_succeeded(&response) {
            log.record(operation_id, *fingerprint, response.clone(), timing.now());
        }
    }
    Ok(Some(response))
}

/// Run the call against `document`, holding its gate.
fn dispatch(context: &CallContext, document: DocumentId) -> Result<String, McpLiveError> {
    let CallContext {
        req_tx,
        wake_ui,
        profile,
        body,
        ..
    } = *context;
    let full_catalog = context.route.catalog == McpToolCatalog::Full;
    // `debug_screenshot` against the LIVE canvas: route through the raster
    // export pipeline on the UI thread instead of the generic dispatch (whose
    // headless tool can only report no-live-canvas). Gate-closed
    // (`OPENPENCIL_DEBUG_TOOLS` unset) falls through to the generic dispatch,
    // which reports UnknownTool exactly like the headless registry that never
    // registered the tool.
    #[cfg(feature = "mcp-debug-tools")]
    if let Some(response) = full_catalog
        .then(|| {
            screenshot::maybe_serve(body, op_mcp::debug_tools_enabled(), |shot_req| {
                request_screenshot(req_tx, wake_ui, document, shot_req)
            })
        })
        .flatten()
    {
        return Ok(response);
    }
    // These tools need either no editor snapshot (`set_active_page`) or only
    // page metadata (`list_pages`). Keep them on the normal MCP
    // parser/registry/serializer path, but do not deep-clone the live
    // document. Neither tool is in the lean catalog, so a lean request skips
    // the fast path.
    if full_catalog {
        if let Some(response) = process_lightweight_live_tool(body, document, req_tx, wake_ui)? {
            return Ok(response);
        }
    }
    // `create_document` writes a file for the untitled document and needs the
    // host's view of it, so it has its own two-step route. Under a profile
    // that refuses it (the lean catalog) the generic dispatch reports the
    // refusal.
    if let Some(response) = create_document_route::serve(body, profile, document, req_tx, wake_ui)?
    {
        return Ok(response);
    }
    // `save_document` without a `filePath` saves the document to its own file.
    if let Some(response) = save_in_place_route::serve(body, profile, document, req_tx, wake_ui)? {
        return Ok(response);
    }
    let (mut state, epoch) = request_snapshot(req_tx, wake_ui, document)?;
    let mut failure: Option<McpLiveError> = None;
    let response = crate::mcp_serve::process_message_with_applier_profiled(
        &mut state,
        body,
        profile,
        |tool_name, local_state, cmd| match request_apply(
            req_tx,
            wake_ui,
            document,
            tool_name.to_string(),
            cmd.clone(),
            Some(epoch),
        ) {
            Ok(ack) => {
                if ack.applied {
                    let _ = local_state.apply(cmd.clone());
                }
                ack.applied
            }
            Err(error) if error.is_tool_error() => {
                failure = Some(error);
                false
            }
            Err(error) => {
                eprintln!("openpencil-desktop mcp: apply failed: {error}");
                false
            }
        },
    )?
    .unwrap_or_default();
    // The dispatcher only knows the applier said `false`; give the client the
    // real reason as a tool error instead of "host rejected command". An
    // unknown outcome travels up as an error instead: the caller records it
    // against the call's `operationId`.
    match failure {
        Some(McpLiveError::OutcomeUnknown) => Err(McpLiveError::OutcomeUnknown),
        Some(error) => Ok(tool_error_response(body, error.to_string()).unwrap_or(response)),
        None => Ok(response),
    }
}

/// Whether the call names any file or folder on disk.
fn has_path_argument(call: &ToolCall) -> bool {
    !path_policy::path_arguments(call).is_empty()
}

/// Whether the call targets a `.op` file on disk (`filePath`, or
/// `save_document`'s `sourceFilePath`).
fn names_a_file(call: &ToolCall) -> bool {
    ["filePath", "sourceFilePath"].iter().any(|key| {
        call.arguments
            .get(*key)
            .is_some_and(|value| !value.trim().is_empty())
    })
}
