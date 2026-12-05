//! A document held by one long tool call must not wedge the endpoint: callers
//! wait a bounded time and a bounded number of them wait, light requests
//! answer meanwhile, and a client that left is not served.

use super::gate_busy_support::*;
use super::test_support::*;
use super::*;
use std::time::Instant as RealInstant;

const LIGHT_LIMIT: Duration = Duration::from_millis(200);

fn one_document() -> TestResolver {
    TestResolver::with_ids(&[(1, true)])
}

fn read_call(id: i64) -> String {
    tool_call(id, "get_document_info", &document_arg(1))
}

fn add_page_call(id: i64, operation: &str) -> String {
    tool_call(
        id,
        "add_page",
        &format!(
            r#"{},"operationId":"{operation}","name":"Late""#,
            document_arg(1)
        ),
    )
}

#[test]
fn a_flood_behind_a_held_document_queues_two_and_refuses_the_rest_at_once() {
    let stall = Stall::new(one_document());
    stall.learn_labels();
    let _held = stall.hold(1, "finalize_design");

    // Each call times itself, from entering the router to its answer, so the
    // measure is the refusal's own latency and not the cost of spawning threads.
    let calls: Vec<_> = (0..100)
        .map(|n| {
            let (documents, link) = (Arc::clone(&stall.documents), stall.link.clone());
            let body = read_call(n);
            thread::spawn(move || {
                let began = RealInstant::now();
                let reply = serve_one_via("/mcp", "", &body, &documents, &link);
                (reply, began.elapsed())
            })
        })
        .collect();
    assert!(
        wait_for(Duration::from_secs(5), || calls
            .iter()
            .filter(|call| call.is_finished())
            .count()
            >= 98),
        "98 of 100 callers should have been refused"
    );
    assert!(
        stall.documents.in_flight().count() <= 3,
        "one holder and two waiters are all that stays in flight"
    );
    assert_eq!(stall.waiting_on(1), 2, "at most two wait");
    assert_eq!(
        calls.iter().filter(|call| !call.is_finished()).count(),
        2,
        "exactly the two waiters are still blocked"
    );

    // Time passing ends their wait too.
    stall.advance_until(Duration::from_secs(4), || {
        calls.iter().all(|c| c.is_finished())
    });
    let mut with_holder = 0;
    let mut quick = 0;
    for call in calls {
        let (reply, took) = call.join().expect("call");
        if took < LIGHT_LIMIT {
            quick += 1;
        }
        let text = error_text(&reply);
        assert!(text.starts_with("Error: [DocumentBusy] "), "{text}");
        assert!(
            text.ends_with("Retry in a moment; nothing was changed."),
            "{text}"
        );
        if text.contains("doc1.op is busy: finalize_design started ") {
            with_holder += 1;
        }
    }
    // The 98 refused at once; the two waiters ended as the clock moved.
    assert!(
        quick >= 98,
        "every refusal answers within {LIGHT_LIMIT:?}: {quick}"
    );
    assert!(
        with_holder >= 90,
        "the refusals name the running tool: {with_holder}"
    );
    let ui = stall.finish();
    assert!(
        !ui.seen
            .iter()
            .any(|kind| matches!(*kind, "snapshot" | "apply")),
        "no refused call reached the document: {:?}",
        ui.seen
    );
}

#[test]
fn the_waiter_is_refused_after_its_budget_with_the_running_tools_name_and_age() {
    let stall = Stall::new(one_document());
    stall.learn_labels();
    let _held = stall.hold(1, "finalize_design");
    stall.clock.advance(Duration::from_secs(4));

    let call = stall.post(&read_call(1));
    assert!(wait_for(Duration::from_secs(5), || stall.waiting_on(1) == 1));
    stall.advance_until(Duration::from_secs(3), || call.is_finished());
    let text = error_text(&call.join().expect("call"));

    let rest = text
        .strip_prefix("Error: [DocumentBusy] doc1.op is busy: finalize_design started ")
        .unwrap_or_else(|| panic!("unexpected text: {text}"));
    let (started, rest) = rest.split_once(" (").expect("a start time");
    assert_eq!(started.split(':').count(), 3, "HH:MM:SS: {started}");
    let (seconds, rest) = rest.split_once(" s ago)").expect("an age");
    assert!(seconds.parse::<u64>().expect("seconds") >= 10, "{text}");
    assert_eq!(
        rest,
        " is still running. Retry in a moment; nothing was changed."
    );
}

#[test]
fn a_busy_refusal_is_a_tool_error_answered_with_http_200() {
    let stall = Stall::new(one_document());
    let _held = stall.hold(1, "finalize_design");
    let waiters: Vec<_> = (0..2).map(|n| stall.post(&read_call(n))).collect();
    assert!(wait_for(Duration::from_secs(5), || stall.waiting_on(1) == 2));
    let refused = serve_one_via("/mcp", "", &read_call(9), &stall.documents, &stall.link);
    assert!(refused.starts_with("HTTP/1.1 200"), "{refused}");
    assert!(is_error(&refused), "{refused}");
    // With no label learned yet, the document is named by its id.
    assert!(error_text(&refused).contains(&format!("{} is busy", full(1))));
    stall.advance_until(Duration::from_secs(4), || {
        waiters.iter().all(|w| w.is_finished())
    });
}

#[test]
fn light_requests_answer_quickly_while_a_document_is_held() {
    let stall = Stall::new(TestResolver::with_ids(&[(1, true), (2, false)]));
    let _held = stall.hold(1, "finalize_design");
    let waiters: Vec<_> = (0..2).map(|n| stall.post(&read_call(n))).collect();
    assert!(wait_for(Duration::from_secs(5), || stall.waiting_on(1) == 2));

    // The first unknown method builds the tool registry once (a one-off cost
    // of the process, not of the request): warm it before timing.
    let unknown = r#"{"jsonrpc":"2.0","id":7,"method":"resources/list"}"#;
    serve_one_via("/mcp", "", unknown, &stall.documents, &stall.link);
    let light = [
        ("unknown method", unknown.to_string(), "/mcp"),
        (
            "initialize",
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#.to_string(),
            "/mcp",
        ),
        (
            "ping",
            r#"{"jsonrpc":"2.0","id":2,"method":"ping"}"#.to_string(),
            "/mcp",
        ),
        (
            "notification",
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#.to_string(),
            "/mcp",
        ),
        (
            "cancelled",
            r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":1}}"#
                .to_string(),
            "/mcp",
        ),
        ("list_documents", tool_call(3, "list_documents", ""), "/mcp"),
        (
            "tools/list",
            r#"{"jsonrpc":"2.0","id":4,"method":"tools/list"}"#.to_string(),
            "/mcp",
        ),
        (
            "lean tools/list",
            r#"{"jsonrpc":"2.0","id":5,"method":"tools/list"}"#.to_string(),
            "/mcp/lean",
        ),
        (
            "shutdown",
            r#"{"jsonrpc":"2.0","id":6,"method":"openpencil/shutdown","params":{"token":"tok"}}"#
                .to_string(),
            "/mcp",
        ),
    ];
    for (name, body, path) in light {
        // On its own thread, so a request stuck behind the gate fails this
        // test instead of hanging it.
        let (documents, link) = (Arc::clone(&stall.documents), stall.link.clone());
        let began = RealInstant::now();
        let call = thread::spawn(move || serve_one_via(path, "", &body, &documents, &link));
        assert!(
            wait_for(LIGHT_LIMIT, || call.is_finished()),
            "{name} did not answer within {LIGHT_LIMIT:?}"
        );
        let took = began.elapsed();
        // A loaded CI runner can stretch a fast answer well past LIGHT_LIMIT;
        // the point is only that the call does not queue behind the gate,
        // whose own budget is ten seconds.
        assert!(
            took < LIGHT_LIMIT + Duration::from_secs(1),
            "{name} took {took:?}"
        );
        let reply = call.join().expect("light call");
        assert!(reply.starts_with("HTTP/1.1 20"), "{name}: {reply}");
    }
    stall.advance_until(Duration::from_secs(4), || {
        waiters.iter().all(|w| w.is_finished())
    });
    let ui = stall.finish();
    // The catalog and the notifications never touched a document: the only
    // thing the UI thread was asked for is the list of documents.
    assert!(
        ui.seen.iter().all(|kind| *kind == "documents"),
        "{:?}",
        ui.seen
    );
}

#[test]
fn the_catalog_does_not_depend_on_the_document_on_screen() {
    let stall = Stall::new(TestResolver::with_ids(&[(1, true), (2, false)]));
    let listed = |path: &str| {
        let reply = serve_one_via(
            path,
            "",
            r#"{"jsonrpc":"2.0","id":4,"method":"tools/list"}"#,
            &stall.documents,
            &stall.link,
        );
        json_body(&reply)["result"]["tools"]
            .as_array()
            .expect("tools")
            .len()
    };
    // 162 static tools plus the 37 built-in kit components; lean has six.
    assert_eq!(listed("/mcp"), 199);
    assert_eq!(listed("/mcp/lean"), 6);
    // A stale id on a bound route does not stop a client listing the tools.
    assert_eq!(listed("/mcp/d/9.abcdef"), 199);
    assert!(stall.finish().seen.is_empty());
}

#[test]
fn a_client_that_left_while_queued_is_not_executed_and_its_slot_is_freed() {
    let stall = Stall::new(one_document());
    let mut held = stall.hold(1, "finalize_design");
    let peer = Arc::new(AtomicBool::new(true));
    let call = stall.post_with_peer(&add_page_call(1, "op-a"), &peer);
    assert!(wait_for(Duration::from_secs(5), || stall.waiting_on(1) == 1));

    peer.store(false, Ordering::SeqCst);
    assert!(
        wait_for(Duration::from_secs(3), || call.is_finished()),
        "the wait ends when the client closes, not when the budget does"
    );
    assert_eq!(call.join().expect("call"), "", "nothing is written back");
    assert_eq!(stall.waiting_on(1), 0, "its place in the queue is free");
    assert_eq!(
        stall.documents.in_flight().count(),
        1,
        "only the holder is left"
    );

    held.release();
    // The same operationId, retried by the client, is applied once.
    let retry = serve_one_via(
        "/mcp",
        "",
        &add_page_call(2, "op-a"),
        &stall.documents,
        &stall.link,
    );
    assert!(!is_error(&retry), "{retry}");
    let mut ui = stall.finish();
    assert_eq!(
        ui.seen.iter().filter(|kind| **kind == "apply").count(),
        1,
        "only the retry reached the document: {:?}",
        ui.seen
    );
    let pages = op_mcp::list_pages_snapshot(&ui.resolver.document_mut(1).state).page_count;
    assert_eq!(pages, 2, "one page added, by the retry");
}

#[test]
fn a_client_that_left_before_its_turn_is_dropped_even_when_the_document_is_free() {
    let stall = Stall::new(one_document());
    let peer = Arc::new(AtomicBool::new(false));
    let reply = stall
        .post_with_peer(&add_page_call(1, "op-b"), &peer)
        .join()
        .expect("call");
    assert_eq!(reply, "");
    assert_eq!(stall.documents.in_flight().count(), 0);
    let ui = stall.finish();
    assert!(
        !ui.seen
            .iter()
            .any(|kind| matches!(*kind, "snapshot" | "apply")),
        "{:?}",
        ui.seen
    );
}

#[test]
fn a_normal_request_still_works_once_the_gate_is_free() {
    let stall = Stall::new(one_document());
    let mut held = stall.hold(1, "finalize_design");
    let waiting = stall.post(&read_call(1));
    assert!(wait_for(Duration::from_secs(5), || stall.waiting_on(1) == 1));
    held.release();
    let reply = waiting.join().expect("call");
    assert!(!is_error(&reply), "{reply}");
    assert_eq!(stall.documents.in_flight().count(), 0);
    let after = serve_one_via("/mcp", "", &read_call(2), &stall.documents, &stall.link);
    assert!(!is_error(&after), "{after}");
}

#[test]
fn the_server_wide_cap_refuses_the_next_heavy_request_at_once() {
    let stall = Stall::new(TestResolver::with_ids(&[(1, true)]));
    let timing = stall.link.timing().clone();
    let admissions: Vec<_> = (0..in_flight::MAX_HEAVY_IN_FLIGHT)
        .map(|_| {
            stall
                .documents
                .in_flight()
                .begin("batch_design", &timing)
                .expect("room")
        })
        .collect();
    let reply = serve_one_via("/mcp", "", &read_call(1), &stall.documents, &stall.link);
    assert!(
        error_text(&reply).starts_with("Error: [DocumentBusy] the editor is busy: 48 MCP requests"),
        "{reply}"
    );
    // list_documents is light: no permit, still answered.
    stall.learn_labels();
    drop(admissions);
    let after = serve_one_via("/mcp", "", &read_call(2), &stall.documents, &stall.link);
    assert!(!is_error(&after), "{after}");
}
