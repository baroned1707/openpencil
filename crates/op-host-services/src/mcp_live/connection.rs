//! Live-MCP accept loop + per-connection dispatch: the TCP `server_loop`,
//! the JSON-RPC/REST `serve_connection` router, and the lightweight tool
//! fast path that needs no full `EditorState` snapshot. Split out of
//! `mcp_live.rs` to keep the spine under the 800-line cap.

use super::*;
use crate::mcp_serve::document_address;
use crate::mcp_serve::tool_profile::McpAccessProfile;

/// How often the accept loop runs the watchdog.
const WATCHDOG_PERIOD: Duration = Duration::from_secs(1);
/// Connection counts above this are logged as they reach a new high.
const CONNECTION_LOG_THRESHOLD: usize = 48;

/// RAII decrement for the live-connection counter — see its use in the
/// per-connection thread. `Drop` runs during normal exit AND panic unwind, so a
/// panicking connection can't leak its reserved slot.
pub(super) struct ConnGuard(Arc<AtomicUsize>);

impl Drop for ConnGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn server_loop(
    listener: TcpListener,
    req_tx: UiSender,
    stop_rx: Receiver<()>,
    admission: Arc<LiveAdmission>,
    quit_flag: Arc<AtomicBool>,
    wake_ui: UiWake,
    client_identity: Arc<Mutex<Option<(String, String)>>>,
    documents: Arc<LiveDocuments>,
    conn_count: Arc<AtomicUsize>,
) {
    // Each document has its own gate (`LiveDocuments`), so a concurrent
    // multi-apply batch can't interleave within a document while calls to
    // other documents proceed. Stateless probes (`ping`/`initialize`) take no
    // gate, so `op`'s liveness probe is never blocked behind an in-flight write.
    // `conn_count` bounds the number of in-flight connection threads.
    let mut watchdog = in_flight_report::WatchdogState::default();
    let mut last_watchdog_tick = std::time::Instant::now();
    let mut connection_high_water = CONNECTION_LOG_THRESHOLD;
    loop {
        // The watchdog rides on the accept loop's own wake-ups (every
        // `ACCEPT_IDLE_SLEEP` when idle): no thread of its own to stop.
        if last_watchdog_tick.elapsed() >= WATCHDOG_PERIOD {
            last_watchdog_tick = std::time::Instant::now();
            documents
                .in_flight()
                .watchdog_tick(&mut watchdog, req_tx.timing().now());
        }
        match stop_rx.try_recv() {
            Ok(()) | Err(TryRecvError::Disconnected) => break,
            Err(TryRecvError::Empty) => {}
        }
        match listener.accept() {
            Ok((mut stream, _addr)) => {
                if let Err(e) = stream.set_nonblocking(false) {
                    eprintln!("openpencil-desktop mcp: accepted stream blocking mode: {e}");
                    continue;
                }
                if conn_count.load(Ordering::Acquire) >= MAX_LIVE_CONNS {
                    // Shed load rather than spawn unbounded threads. Last resort:
                    // heavy requests are capped far below this, so reaching it
                    // means this many connections are open at once.
                    let _ = stream.set_write_timeout(Some(ACCEPT_IDLE_SLEEP));
                    let _ = crate::mcp_serve::write_mcp_http_response(
                        &mut stream,
                        "503 Service Unavailable",
                        &format!(
                            r#"{{"jsonrpc":"2.0","error":{{"code":-32000,"message":"server busy: {MAX_LIVE_CONNS} connections are open at once; retry shortly"}},"id":null}}"#
                        ),
                    );
                    continue;
                }
                // Handle each connection on its own thread so a long write
                // (which waits on the UI thread) doesn't stall concurrent
                // pings. Threads are short-lived and detached.
                let open = conn_count.fetch_add(1, Ordering::AcqRel) + 1;
                if open > connection_high_water {
                    connection_high_water = open;
                    documents
                        .in_flight()
                        .log()
                        .line(&format!("connections high water: {open} open"));
                }
                let req_tx = req_tx.clone();
                let admission = Arc::clone(&admission);
                let documents = Arc::clone(&documents);
                let quit = Arc::clone(&quit_flag);
                let conns = Arc::clone(&conn_count);
                let wake = Arc::clone(&wake_ui);
                let identity = Arc::clone(&client_identity);
                let spawned = thread::Builder::new()
                    .name("op-mcp-live-conn".into())
                    .stack_size(LIVE_CONN_STACK_SIZE)
                    .spawn(move || {
                        // RAII: decrement the live-connection count even if
                        // `serve_connection` panics. Without this, a panic would
                        // leak the slot, and after MAX_LIVE_CONNS panics the
                        // server would wedge into permanent load-shedding.
                        let _conn_guard = ConnGuard(conns);
                        let mut stream = stream;
                        let _ = stream.set_read_timeout(Some(UI_ACK_TIMEOUT));
                        let _ = stream.set_write_timeout(Some(UI_ACK_TIMEOUT));
                        let peer = peer_liveness::SocketPeer::of(&stream);
                        if let Err(e) = serve_connection_with_peer(
                            &mut stream,
                            &peer,
                            &req_tx,
                            &admission,
                            &documents,
                            &quit,
                            &wake,
                            &identity,
                        ) {
                            eprintln!("openpencil-desktop mcp: {e}");
                            let _ = crate::mcp_serve::write_mcp_http_response(
                                &mut stream,
                                "500 Internal Server Error",
                                &error_json(&e.to_string()),
                            );
                        }
                    });
                if spawned.is_err() {
                    // The closure (and its `conns` clone) was dropped without
                    // running — undo the count we reserved above.
                    conn_count.fetch_sub(1, Ordering::AcqRel);
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                thread::sleep(ACCEPT_IDLE_SLEEP);
            }
            Err(e) => {
                eprintln!("openpencil-desktop mcp: accept: {e}");
                thread::sleep(ACCEPT_IDLE_SLEEP);
            }
        }
    }
}

/// [`serve_connection_with_peer`] for a stream that cannot tell whether its
/// client is still there (an in-memory one).
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(super) fn serve_connection<S: std::io::Read + std::io::Write>(
    stream: &mut S,
    req_tx: &UiSender,
    admission: &LiveAdmission,
    documents: &LiveDocuments,
    quit_flag: &AtomicBool,
    wake_ui: &UiWake,
    client_identity: &Mutex<Option<(String, String)>>,
) -> Result<(), McpLiveError> {
    serve_connection_with_peer(
        stream,
        &peer_liveness::AlwaysOpen,
        req_tx,
        admission,
        documents,
        quit_flag,
        wake_ui,
        client_identity,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn serve_connection_with_peer<S: std::io::Read + std::io::Write>(
    stream: &mut S,
    peer: &dyn peer_liveness::PeerLiveness,
    req_tx: &UiSender,
    admission: &LiveAdmission,
    documents: &LiveDocuments,
    quit_flag: &AtomicBool,
    wake_ui: &UiWake,
    client_identity: &Mutex<Option<(String, String)>>,
) -> Result<(), McpLiveError> {
    // A refused body FRAMING (over a route's declared cap, or missing the
    // `Content-Length` a route requires) is a client fault detected before a
    // single body byte was read — answer it with its own status (413 for an
    // oversized JSON-RPC call or document) instead of letting it bubble out as
    // a 500. See `mcp_serve::body_limits`.
    let req = match crate::mcp_serve::read_http_request_limited(
        stream,
        crate::mcp_serve::body_limits::BodyLimits::LIVE,
    ) {
        Ok(req) => req,
        Err(crate::mcp_serve::McpServeError::Framing { status, message }) => {
            return write_http_with_origin(
                stream,
                status,
                &crate::mcp_serve::rest_error_body(&message),
                None,
            );
        }
        Err(e) => return Err(e.into()),
    };
    let token = admission.token();
    // The one origin this request may be answered to (never `*`) — computed
    // once and threaded through every reply below, refusals included.
    let cors_origin = admission::cors_origin_for(&req, admission);
    // Gate 1 (see `admission.rs`): browser screening, ahead of ALL routing —
    // including the preflight and the stateless probes, so a foreign page
    // cannot even fingerprint this endpoint. `Host`/`Origin` are not
    // page-forgeable, which is what closes DNS rebinding.
    if let Err(denial) = admission::check_boundary(&req, admission) {
        return write_http_with_origin(
            stream,
            denial.http_status(),
            &admission::denial_json_rpc(&req.body, denial),
            cors_origin,
        );
    }
    // Gate 2: the opt-in bearer token. A no-op while `mcp_require_token` is off.
    if let Err(denial) = admission::check_bearer(&req, admission) {
        return write_http_with_origin(
            stream,
            denial.http_status(),
            &admission::denial_json_rpc(&req.body, denial),
            cors_origin,
        );
    }
    if req.method == "OPTIONS" {
        if design_md_route::is_design_md_path(&req.path) {
            return design_md_route::write_preflight(stream, cors_origin);
        }
        // The preflight is scoped exactly like the request it precedes: a
        // browser only proceeds when the reply names ITS origin, so this is
        // what stops a non-accepted extension from reaching the ingress.
        return write_http_with_origin(stream, "204 No Content", "", cors_origin);
    }
    // TS live-canvas whole-document sync (REST `POST /api/mcp/document`),
    // distinct from the JSON-RPC `/mcp` path below. Lets a TS whole-doc-sync
    // client (`setSyncDocument` → POST `{document}`) drive THIS editor's
    // on-screen canvas, mirroring `apps/web/server/api/mcp/document.post.ts`.
    if crate::mcp_serve::is_document_sync_route(&req.method, &req.path) {
        // Whole-document replacement of the live (possibly SHARED) document.
        // The local desktop and a self-hosted serve-web daemon trust every
        // caller that clears the `Host`/`Origin` boundary above — the online
        // multi-tenant daemon is a separate request loop with its own
        // per-account auth — so no per-instance token is demanded here. The
        // REST route answers `{ok,error}`, not JSON-RPC.
        return serve_document_sync(stream, req_tx, wake_ui, documents, &req.body);
    }
    // Content-free design-token evidence from the Chrome extension. This
    // route queues an asynchronous LLM request only; it never snapshots or
    // mutates the live document and therefore takes no document gate.
    if design_md_route::is_design_md_path(&req.path) {
        return design_md_route::serve_design_md(stream, req_tx, wake_ui, &req, cors_origin);
    }
    // Insert-only browser-extension ingress (`POST /api/import/web-snapshot`).
    // Deliberately before the general `/mcp` router — see `snapshot_ingest`
    // for why this one route accepts an extension origin and what that does
    // (and does not) grant.
    if snapshot_ingest::is_snapshot_ingest_route(&req.method, &req.path) {
        return snapshot_ingest::serve_snapshot_ingest(
            stream,
            req_tx,
            wake_ui,
            documents,
            &req,
            cors_origin,
        );
    }
    // `/mcp` (and `/`) serve the full catalog; `/mcp/lean` the six-tool lean
    // one the terminal-integration writer installs when asked to; the
    // `/mcp/d/<N>` forms bind the connection to one document.
    let Some(route) = document_address::parse_route(&req.path) else {
        return write_http(stream, "404 Not Found", r#"{"error":"Not found"}"#);
    };
    let profile = McpAccessProfile::UNRESTRICTED.with_catalog(route.catalog);
    if req.method != "POST" {
        return write_http(
            stream,
            "405 Method Not Allowed",
            crate::mcp_serve::METHOD_NOT_ALLOWED_BODY,
        );
    }
    // Token-authed graceful shutdown: ack, then flag the UI thread to exit
    // the event loop. No pid-kill ⇒ no signal-the-wrong-process race.
    if let Some(id) = crate::mcp_serve::shutdown_request_id(&req.body, token) {
        write_json_rpc_response(stream, &crate::mcp_serve::shutdown_ok_response(&id))?;
        quit_flag.store(true, Ordering::Release);
        wake_ui();
        return Ok(());
    }
    // Stateless handshake/liveness methods must NOT block on the UI thread or
    // take the stateful lock, so `op`'s `ping` probe stays fast and never
    // false-negatives a busy editor. The live `ping` reply carries our
    // identity token so the CLI can confirm THIS server published the file.
    match crate::mcp_serve::classify_stateless(&req.body) {
        crate::mcp_serve::Stateless::Respond(resp) => {
            // Capture the client's declared identity off the SAME
            // `initialize` request `classify_stateless` just answered —
            // the ONLY message this wire protocol carries a name in.
            // Always overwrite (not "first wins"): a later `initialize`
            // means a different tool connected, and the badge should
            // say who is ACTUALLY driving now.
            if let Some(name) = crate::mcp_serve::parse_client_info_name(&req.body) {
                if let Ok(mut identity) = client_identity.lock() {
                    *identity = Some((name, MCP_CLIENT_COLOR.to_string()));
                }
            }
            return write_json_rpc_response(stream, &resp);
        }
        crate::mcp_serve::Stateless::Swallow => {
            return write_json_rpc_response(stream, "");
        }
        crate::mcp_serve::Stateless::Ping(id) => {
            // An unauthenticated ping (the flag is on and no bearer came with
            // it) must not hand out the instance token: it authenticates
            // `openpencil/shutdown`.
            let revealed = admission::is_authenticated(&req, admission).then_some(token);
            let in_flight = documents.in_flight().count();
            return write_json_rpc_response(stream, &live_ping_response(&id, revealed, in_flight));
        }
        crate::mcp_serve::Stateless::NeedsState => {}
    }
    // Everything from here down reads or writes a live document — every
    // `tools/call`, not just the write ones. The `Host`/`Origin` boundary and
    // the opt-in bearer token (both above, see `admission.rs`) are the gates
    // the local desktop applies; `CollabGatePolicy` (which still runs on the UI
    // thread for each apply) decides what a session permits, and file-touching
    // tools are confined to the open documents' project folders
    // (`path_policy`). The online multi-tenant daemon authenticates per account
    // in its own request loop, not here.
    live_call::serve_call(
        stream, peer, &req, route, profile, req_tx, wake_ui, documents, admission,
    )
}

/// Dispatch live tools whose registry snapshot is independent of the full
/// [`EditorState`]. Returning `None` delegates to the general snapshot path.
pub(super) fn process_lightweight_live_tool(
    line: &str,
    document: DocumentId,
    req_tx: &UiSender,
    wake_ui: &UiWake,
) -> Result<Option<String>, McpLiveError> {
    let Some(call) = op_mcp::parse_tool_call(line) else {
        return Ok(None);
    };
    let is_write = match call.tool.as_str() {
        "set_active_page" => true,
        "list_pages" => false,
        _ => return Ok(None),
    };

    let mut registry = op_mcp::ToolRegistry::default();
    if is_write {
        registry.register(Box::new(op_mcp::set_active_page_snapshot()));
    } else {
        registry.register(Box::new(request_list_pages(req_tx, wake_ui, document)?));
    }
    let mut failure: Option<McpLiveError> = None;
    let response =
        crate::mcp_serve::process_tool_message_with_registry(&registry, line, |tool_name, cmd| {
            if !is_write {
                return false;
            }
            // No snapshot was taken on this path, so there is no epoch to hold
            // the apply to.
            match request_apply(
                req_tx,
                wake_ui,
                document,
                tool_name.to_string(),
                cmd.clone(),
                None,
            ) {
                Ok(ack) => ack.applied,
                Err(error) if error.is_tool_error() => {
                    failure = Some(error);
                    false
                }
                Err(e) => {
                    eprintln!("openpencil-desktop mcp: apply failed: {e}");
                    false
                }
            }
        })?;
    match failure {
        Some(McpLiveError::OutcomeUnknown) => Err(McpLiveError::OutcomeUnknown),
        Some(error) => Ok(crate::mcp_serve::document_address::tool_error_response(
            line,
            error.to_string(),
        )
        .or(response)),
        None => Ok(response),
    }
}

#[cfg(test)]
#[path = "lean_route_tests.rs"]
mod lean_route_tests;
#[cfg(test)]
#[path = "method_not_allowed_tests.rs"]
mod method_not_allowed_tests;
