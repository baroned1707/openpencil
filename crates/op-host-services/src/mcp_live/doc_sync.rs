//! TS-parity whole-document sync (`POST /api/mcp/document`) and the shared
//! JSON-RPC response writer. Split out of `mcp_live.rs` to keep the spine
//! under the 800-line cap.

use super::*;

/// Monotonic counter for the whole-document sync `version` reported back to a
/// TS whole-doc-sync client (parity with `setSyncDocument`'s monotonic
/// version). Process-global so concurrent connections still get distinct,
/// increasing versions; the exact starting value is not part of the contract.
pub(super) static LIVE_SYNC_VERSION: AtomicU64 = AtomicU64::new(0);

/// Handle a TS-style whole-document sync (`POST /api/mcp/document`): validate
/// the body, swap the document into the live `EditorState` on the UI thread,
/// and reply `{ok:true,version}` (or HTTP 400 with `{ok:false,error}`).
pub(super) fn serve_document_sync<S: std::io::Read + std::io::Write>(
    stream: &mut S,
    req_tx: &UiSender,
    wake_ui: &UiWake,
    documents: &LiveDocuments,
    body: &str,
) -> Result<(), McpLiveError> {
    let request = match crate::mcp_serve::parse_document_sync_request(body) {
        Ok(request) => request,
        // A refused envelope is a client fault → 400, matching the TS
        // validation 400s in `document.post.ts`. `Display` is transparent,
        // so the body text is unchanged.
        Err(e) => {
            return write_http(
                stream,
                "400 Bad Request",
                &crate::mcp_serve::rest_error_body(&e.to_string()),
            );
        }
    };
    let editor_meta = request.resolved_editor_meta(request.embedded_editor_meta.clone());
    if request.metadata_only {
        // Sync always targets the document on screen: serialize with that
        // document's own calls.
        let active = active_document(req_tx, wake_ui)?;
        let heavy = match documents
            .in_flight()
            .begin("document-sync", req_tx.timing())
        {
            Ok(heavy) => heavy,
            Err(busy) => return write_busy(stream, &busy),
        };
        let gate = documents.gate(active);
        let _guard = match take_turn(&gate, &heavy, active, req_tx) {
            Ok(guard) => guard,
            Err(busy) => return write_busy(stream, &busy),
        };
        return match request_update_editor_meta(req_tx, wake_ui, editor_meta) {
            Ok(true) => write_http(
                stream,
                "200 OK",
                &crate::mcp_serve::document_sync_ok(LIVE_SYNC_VERSION.load(Ordering::Relaxed)),
            ),
            Ok(false) => write_http(
                stream,
                "409 Conflict",
                &crate::mcp_serve::rest_error_body(
                    "editor metadata sync is disabled while collaboration is active",
                ),
            ),
            Err(transport_err) => write_http(
                stream,
                "500 Internal Server Error",
                &crate::mcp_serve::rest_error_body(&transport_err.to_string()),
            ),
        };
    }
    // Load OFF the UI thread (parse only — no skia; layout runs at paint) so a
    // large document never pins the UI thread or holds the lock during the
    // parse. A load failure is a client fault → 400, like the TS validation
    // 400s in `document.post.ts`.
    let loaded = match op_pen_loader::load_canonical(request.document_json) {
        Ok(loaded) => loaded,
        Err(e) => {
            return write_http(
                stream,
                "400 Bad Request",
                &crate::mcp_serve::rest_error_body(&e.to_string()),
            );
        }
    };
    for w in &loaded.warnings {
        eprintln!("openpencil-desktop mcp: document-sync schema warning: {w:?}");
    }
    // Serialize the swap against concurrent live writes to the same document
    // (same gate the JSON-RPC apply path takes). The gate is now held only for
    // the fast in-memory replace, not the parse — so a huge document can't
    // time out mid-load while still eventually mutating the doc.
    let active = active_document(req_tx, wake_ui)?;
    let heavy = match documents
        .in_flight()
        .begin("document-sync", req_tx.timing())
    {
        Ok(heavy) => heavy,
        Err(busy) => return write_busy(stream, &busy),
    };
    let gate = documents.gate(active);
    let _guard = match take_turn(&gate, &heavy, active, req_tx) {
        Ok(guard) => guard,
        Err(busy) => return write_busy(stream, &busy),
    };
    match request_replace(req_tx, wake_ui, loaded.value, editor_meta) {
        Ok(true) => {
            let version = LIVE_SYNC_VERSION.fetch_add(1, Ordering::Relaxed) + 1;
            write_http(
                stream,
                "200 OK",
                &crate::mcp_serve::document_sync_ok(version),
            )
        }
        Ok(false) => write_http(
            stream,
            "409 Conflict",
            &crate::mcp_serve::rest_error_body(
                "whole-document sync is disabled while collaboration is active",
            ),
        ),
        // The UI thread is gone or didn't ack in time — a server fault, mapped
        // to 500 (TS throws → 500 for server-side failures).
        Err(transport_err) => write_http(
            stream,
            "500 Internal Server Error",
            &crate::mcp_serve::rest_error_body(&transport_err.to_string()),
        ),
    }
}

/// A REST route's turn on `document`'s gate: the same bounded wait a tool call
/// gets (these routes carry no client probe).
pub(super) fn take_turn<'a, 'b>(
    gate: &'a DocumentGate,
    heavy: &'b in_flight::Admission<'b>,
    document: DocumentId,
    req_tx: &UiSender,
) -> Result<gate_wait::Turn<'a, 'b, operation_log::OperationLog>, McpLiveError> {
    acquire_gate(
        gate,
        heavy,
        document,
        &req_tx.label_of(document),
        req_tx.timing(),
        req_tx.timing().gate_deadline(),
        &peer_liveness::AlwaysOpen,
    )
}

/// `503` for a REST request whose turn was refused: nothing was changed.
fn write_busy<S: std::io::Write>(stream: &mut S, busy: &McpLiveError) -> Result<(), McpLiveError> {
    write_http(stream, "503 Service Unavailable", &busy_rest_body(busy))
}

pub(super) fn write_json_rpc_response<S: std::io::Write>(
    stream: &mut S,
    response: &str,
) -> Result<(), McpLiveError> {
    if response.is_empty() {
        write_http(stream, "202 Accepted", "")
    } else {
        write_http(stream, "200 OK", response)
    }
}

/// `mcp_serve::write_mcp_http_response` lifted into this module's error type.
/// Every handler here answers by `return`ing a write, so without the lift each
/// one would spell out `Ok(mcp_serve::write_mcp_http_response(..)?)` — this
/// keeps them one-liners and puts the `McpServeError` → [`McpLiveError`] hop
/// in exactly one place.
pub(super) fn write_http<S: std::io::Write>(
    stream: &mut S,
    status: &str,
    body: &str,
) -> Result<(), McpLiveError> {
    Ok(crate::mcp_serve::write_mcp_http_response(
        stream, status, body,
    )?)
}

/// Same lift for the origin-scoped writer. `cors_origin` is echoed verbatim
/// as `Access-Control-Allow-Origin` when `Some`, and the header is omitted
/// entirely when `None`. Callers on this endpoint pass the ONE origin the
/// admission boundary accepted (`admission::cors_origin_for`) — the
/// permissive `*` that [`write_http`] emits is not a value any browser-facing
/// route here should answer with.
pub(super) fn write_http_with_origin<S: std::io::Write>(
    stream: &mut S,
    status: &str,
    body: &str,
    cors_origin: Option<&str>,
) -> Result<(), McpLiveError> {
    Ok(crate::mcp_serve::write_mcp_http_response_with_origin(
        stream,
        status,
        body,
        cors_origin,
    )?)
}
