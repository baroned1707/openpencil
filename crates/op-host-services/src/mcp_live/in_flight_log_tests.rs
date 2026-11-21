//! What the registry reports: `list_documents`, `ping`, the watchdog and the
//! rotating log file.

use super::gate_busy_support::*;
use super::in_flight::{InFlightView, RequestState, Slot};
use super::in_flight_report::{describe_in_flight, watchdog_step, WatchdogState};
use super::live_log::{McpLog, LOG_FILE_NAME, LOG_KEEP};
use super::test_support::*;
use super::*;
use std::path::PathBuf;
use std::time::{Instant as RealInstant, SystemTime};

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "op-mcp-live-log-{name}-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos())
    ));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn view(
    id: u64,
    tool: &str,
    state: RequestState,
    slot: Slot,
    since: Option<RealInstant>,
) -> InFlightView {
    InFlightView {
        id,
        tool: tool.to_string(),
        label: "doc.op".to_string(),
        state,
        slot: Some(slot),
        running_since: since,
        running_wall: since.map(|_| SystemTime::now()),
        waited: Duration::ZERO,
        thread: "t".to_string(),
    }
}

fn log_text(dir: &std::path::Path) -> String {
    std::fs::read_to_string(dir.join(LOG_FILE_NAME)).unwrap_or_default()
}

fn ping_meta(stall: &Stall) -> serde_json::Value {
    let reply = serve_one_via(
        "/mcp",
        "",
        r#"{"jsonrpc":"2.0","id":2,"method":"ping"}"#,
        &stall.documents,
        &stall.link,
    );
    json_body(&reply)["result"]["_meta"].clone()
}

#[test]
fn describe_in_flight_names_the_runner_and_counts_the_waiters() {
    let now = RealInstant::now();
    let slot = Slot::Document(DocumentId(2));
    let views = vec![
        view(
            1,
            "finalize_design",
            RequestState::Running,
            slot,
            Some(now - Duration::from_secs(95)),
        ),
        view(2, "batch_design", RequestState::Waiting, slot, None),
        view(3, "batch_design", RequestState::Waiting, slot, None),
        view(
            4,
            "read_nodes",
            RequestState::Running,
            Slot::Document(DocumentId(5)),
            Some(now),
        ),
    ];
    let summary = describe_in_flight(&views, now);
    assert_eq!(summary.total, 4);
    let busy = &summary.by_slot[&slot];
    assert_eq!(busy.waiting, 2);
    let running = busy.running.as_ref().expect("a runner");
    assert_eq!(
        (running.tool.as_str(), running.seconds),
        ("finalize_design", 95)
    );
    assert_eq!(summary.by_slot[&Slot::Document(DocumentId(5))].waiting, 0);
    assert!(describe_in_flight(&[], now).by_slot.is_empty());
}

#[test]
fn the_watchdog_reports_at_30_seconds_then_every_60_and_sums_refusals_per_minute() {
    let start = RealInstant::now();
    let slot = Slot::Document(DocumentId(2));
    let views = vec![view(
        7,
        "finalize_design",
        RequestState::Running,
        slot,
        Some(start),
    )];
    let mut state = WatchdogState::default();
    let at = |seconds: u64| start + Duration::from_secs(seconds);

    assert!(watchdog_step(&mut state, &views, at(0), 0).lines.is_empty());
    assert!(watchdog_step(&mut state, &views, at(29), 0)
        .lines
        .is_empty());
    let first = watchdog_step(&mut state, &views, at(30), 0).lines;
    assert_eq!(first.len(), 1, "{first:?}");
    assert!(
        first[0].starts_with("STILL RUNNING tool=finalize_design doc=d2 for 30 s"),
        "{first:?}"
    );
    assert!(watchdog_step(&mut state, &views, at(89), 0)
        .lines
        .is_empty());
    let second = watchdog_step(&mut state, &views, at(95), 0).lines;
    assert!(
        second[0].starts_with("STILL RUNNING tool=finalize_design doc=d2 for 95 s"),
        "{second:?}"
    );

    let minute = watchdog_step(&mut state, &views, at(100), 17);
    assert_eq!(minute.refusals_reported, 17);
    assert!(
        minute
            .lines
            .contains(&"DocumentBusy refusals: 17 in the last minute".to_string()),
        "{:?}",
        minute.lines
    );
    // The finished request is forgotten.
    assert!(watchdog_step(&mut state, &[], at(200), 0).lines.is_empty());
}

#[test]
fn a_quiet_server_lists_documents_exactly_as_before() {
    let stall = Stall::new(TestResolver::with_ids(&[(1, true), (2, false)]));
    let reply = serve_one_via(
        "/mcp",
        "",
        &tool_call(1, "list_documents", ""),
        &stall.documents,
        &stall.link,
    );
    let mut open = TestResolver::with_ids(&[(1, true), (2, false)]).documents();
    for listing in &mut open {
        listing.nonce = Some(stall.link.nonce());
    }
    let text = json_body(&reply)["result"]["content"][0]["text"]
        .as_str()
        .expect("text")
        .to_string();
    assert_eq!(
        text,
        crate::mcp_serve::document_listing::listings_json(&open)
    );
    assert!(
        !text.contains("running") && !text.contains("waiting"),
        "{text}"
    );
    let meta = ping_meta(&stall);
    assert!(meta.get("inFlight").is_none(), "{meta}");
}

#[test]
fn a_held_document_shows_its_running_tool_and_waiters_and_ping_shows_the_count() {
    let stall = Stall::new(TestResolver::with_ids(&[(1, true), (2, false)]));
    let _held = stall.hold(1, "finalize_design");
    stall.clock.advance(Duration::from_secs(7));
    let waiters: Vec<_> = (0..2)
        .map(|n| stall.post(&tool_call(n, "get_document_info", &document_arg(1))))
        .collect();
    assert!(wait_for(Duration::from_secs(5), || stall.waiting_on(1) == 2));

    let reply = serve_one_via(
        "/mcp",
        "",
        &tool_call(9, "list_documents", ""),
        &stall.documents,
        &stall.link,
    );
    let text = json_body(&reply)["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .to_string();
    let rows: Vec<serde_json::Value> = serde_json::from_str(&text).expect("rows");
    assert_eq!(rows[0]["running"]["tool"], "finalize_design");
    assert!(
        rows[0]["running"]["seconds"].as_u64().unwrap() >= 7,
        "{text}"
    );
    assert_eq!(rows[0]["waiting"], 2);
    assert!(
        rows[1].get("running").is_none() && rows[1].get("waiting").is_none(),
        "{text}"
    );

    assert_eq!(
        ping_meta(&stall)["inFlight"],
        3,
        "the runner and two waiters"
    );
    stall.advance_until(Duration::from_secs(4), || {
        waiters.iter().all(|w| w.is_finished())
    });
}

#[test]
fn the_log_file_is_private_and_rotates_keeping_three_old_files() {
    let dir = scratch("rotate").join("logs");
    let log = McpLog::open_with_limit(&dir, 600);
    for n in 0..60 {
        log.line(&format!(
            "SLOW tool=batch_design doc=d1 total=7 s waited=0 s outcome=ok n={n}"
        ));
    }
    let names: std::collections::BTreeSet<String> = std::fs::read_dir(&dir)
        .expect("log dir")
        .map(|entry| {
            entry
                .expect("entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    let expected: std::collections::BTreeSet<String> = std::iter::once(LOG_FILE_NAME.to_string())
        .chain((1..=LOG_KEEP).map(|n| format!("{LOG_FILE_NAME}.{n}")))
        .collect();
    assert_eq!(names, expected, "the current file and three rotated ones");
    for name in &names {
        assert!(
            std::fs::metadata(dir.join(name)).unwrap().len() <= 600,
            "{name}"
        );
    }
    // The newest lines are in the current file, the oldest are gone.
    assert!(log_text(&dir).contains("n=59"));
    let all: String = names
        .iter()
        .map(|name| std::fs::read_to_string(dir.join(name)).unwrap())
        .collect();
    assert!(
        !all.contains("n=0 ") && !all.ends_with("n=0"),
        "the oldest line was dropped"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode =
            |path: &std::path::Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&dir), 0o700);
        assert_eq!(mode(&dir.join(LOG_FILE_NAME)), 0o600);
    }
    let _ = std::fs::remove_dir_all(dir.parent().unwrap());
}

#[test]
fn slow_waits_slow_runs_refusals_and_dropped_clients_reach_the_log() {
    let root = scratch("events");
    let dir = root.join("logs");
    let stall = Stall::with_documents(
        TestResolver::with_ids(&[(1, true)]),
        LiveDocuments::with_log(McpLog::open(&dir)),
    );
    let mut watchdog = WatchdogState::default();
    let in_flight = stall.documents.in_flight();
    in_flight.watchdog_tick(&mut watchdog, stall.link.timing().now());

    // A waiter that waits 6 s behind a held document: WAITED, then SLOW.
    let mut held = stall.hold(1, "finalize_design");
    let waiter = stall.post(&tool_call(1, "get_document_info", &document_arg(1)));
    assert!(wait_for(Duration::from_secs(5), || stall.waiting_on(1) == 1));
    stall.clock.advance(Duration::from_secs(6));
    held.release();
    assert!(!is_error(&waiter.join().expect("waiter")));
    // A waiter whose client leaves: DROPPED.
    let mut held = stall.hold(1, "finalize_design");
    let peer = Arc::new(AtomicBool::new(true));
    let gone = stall.post_with_peer(&tool_call(2, "get_document_info", &document_arg(1)), &peer);
    assert!(wait_for(Duration::from_secs(5), || stall.waiting_on(1) == 1));
    peer.store(false, Ordering::SeqCst);
    assert!(
        wait_for(Duration::from_secs(3), || gone.is_finished()),
        "a client that left ends its wait"
    );
    gone.join().expect("dropped call");
    // Refusals, and a runner that is still running at 30 s.
    let waiters: Vec<_> = (0..2)
        .map(|n| stall.post(&tool_call(10 + n, "get_document_info", &document_arg(1))))
        .collect();
    assert!(wait_for(Duration::from_secs(5), || stall.waiting_on(1) == 2));
    for n in 0..3 {
        let refused = serve_one_via(
            "/mcp",
            "",
            &tool_call(20 + n, "get_document_info", &document_arg(1)),
            &stall.documents,
            &stall.link,
        );
        assert!(is_error(&refused));
    }
    stall.clock.advance(Duration::from_secs(61));
    in_flight.watchdog_tick(&mut watchdog, stall.link.timing().now());
    stall.advance_until(Duration::from_secs(4), || {
        waiters.iter().all(|w| w.is_finished())
    });
    held.release();
    let _ = stall.finish();

    let text = log_text(&dir);
    for expected in [
        "WAITED tool=get_document_info doc=d1 waited=6 s behind=finalize_design",
        "SLOW tool=get_document_info doc=d1 total=6 s waited=6 s outcome=ok",
        "DROPPED tool=get_document_info doc=d1 client closed after waiting",
        "STILL RUNNING tool=finalize_design doc=d1 for 61 s",
        "DocumentBusy refusals: 3 in the last minute",
    ] {
        assert!(text.contains(expected), "missing `{expected}` in:\n{text}");
    }
    assert!(
        !text.contains("get_document_info\",") && !text.contains("documentId"),
        "no request bodies"
    );
    let _ = std::fs::remove_dir_all(root);
}
