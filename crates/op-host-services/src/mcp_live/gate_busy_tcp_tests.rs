//! The same stall over real sockets and the real accept loop: no thread leaks,
//! the connection count comes back to zero, and a client that closed its
//! socket is never served.

use super::gate_busy_support::wait_for;
use super::in_flight::Slot;
use super::test_support::*;
use super::*;
use std::io::{Read, Write};
use std::net::TcpStream;

/// A live server over a stub UI thread that pumps it until told to stop.
struct Live {
    port: u16,
    clock: TestClock,
    connections: Arc<AtomicUsize>,
    documents: Arc<LiveDocuments>,
    stop: Arc<AtomicBool>,
    ui: Option<thread::JoinHandle<TestResolver>>,
}

impl Live {
    fn start(log_dir: Option<std::path::PathBuf>) -> Self {
        let clock = TestClock::new();
        let mut server = McpLiveServer::start_with_options(
            0,
            || {},
            LiveOptions {
                clock: Some(Arc::new(clock.clone())),
                log_dir,
                ..LiveOptions::default()
            },
        )
        .expect("live server");
        let port = server.port();
        let connections = Arc::clone(&server.connections);
        let documents = Arc::clone(&server.documents);
        let stop = Arc::new(AtomicBool::new(false));
        let stop_ui = Arc::clone(&stop);
        let ui = thread::spawn(move || {
            let mut resolver = TestResolver::with_ids(&[(1, true)]);
            while !stop_ui.load(Ordering::SeqCst) {
                server.pump(&mut resolver);
                thread::sleep(Duration::from_millis(2));
            }
            resolver
        });
        Self {
            port,
            clock,
            connections,
            documents,
            stop,
            ui: Some(ui),
        }
    }

    fn connect(&self) -> TcpStream {
        let stream = TcpStream::connect(("127.0.0.1", self.port)).expect("connect");
        stream
            .set_read_timeout(Some(Duration::from_secs(15)))
            .expect("timeout");
        stream
    }

    fn send(&self, stream: &mut TcpStream, body: &str) {
        let request = format!(
            "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nContent-Length: {}\r\n\r\n{body}",
            self.port,
            body.len()
        );
        stream.write_all(request.as_bytes()).expect("send");
    }

    fn post(&self, body: &str) -> String {
        let mut stream = self.connect();
        self.send(&mut stream, body);
        let mut reply = String::new();
        let _ = stream.read_to_string(&mut reply);
        reply
    }

    fn hold(&self, tool: &'static str) -> (mpsc::Sender<()>, thread::JoinHandle<()>) {
        let documents = Arc::clone(&self.documents);
        let timing = self.clock.timing();
        let (held_tx, held_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel::<()>();
        let join = thread::spawn(move || {
            let id = DocumentId(1);
            let heavy = documents
                .in_flight()
                .begin(tool, &timing)
                .expect("admitted");
            let gate = documents.gate(id);
            let turn = document_gates::acquire_gate(
                &gate,
                &heavy,
                id,
                "doc",
                &timing,
                timing.gate_deadline(),
                &peer_liveness::AlwaysOpen,
            )
            .expect("free");
            held_tx.send(()).expect("held");
            let _ = release_rx.recv();
            drop(turn);
        });
        held_rx.recv().expect("held");
        (release_tx, join)
    }

    fn waiting(&self) -> usize {
        self.documents
            .in_flight()
            .views()
            .iter()
            .filter(|view| {
                view.state == in_flight::RequestState::Waiting
                    && view.slot == Some(Slot::Document(DocumentId(1)))
            })
            .count()
    }

    fn stop(mut self) -> TestResolver {
        self.stop.store(true, Ordering::SeqCst);
        self.ui.take().expect("ui").join().expect("ui thread")
    }
}

fn read(id: i64) -> String {
    tool_call(id, "get_document_info", &document_arg(1))
}

#[test]
fn a_hundred_clients_behind_a_held_document_leave_no_thread_behind() {
    let live = Live::start(None);
    let (release, holder) = live.hold("finalize_design");

    let clients: Vec<_> = (0..100)
        .map(|n| {
            let port = live.port;
            let body = read(n);
            thread::spawn(move || {
                let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect");
                stream
                    .set_read_timeout(Some(Duration::from_secs(20)))
                    .expect("timeout");
                let request = format!(
                    "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                );
                stream.write_all(request.as_bytes()).expect("send");
                let mut reply = String::new();
                let _ = stream.read_to_string(&mut reply);
                reply
            })
        })
        .collect();
    assert!(
        wait_for(Duration::from_secs(10), || clients
            .iter()
            .filter(|client| client.is_finished())
            .count()
            >= 98),
        "98 clients should be refused promptly"
    );
    assert!(
        live.connections.load(Ordering::Acquire) <= 3,
        "refused connections are gone"
    );
    assert_eq!(live.waiting(), 2);

    // Light requests are answered while the document is held.
    let began = std::time::Instant::now();
    let ping = live.post(r#"{"jsonrpc":"2.0","id":2,"method":"ping"}"#);
    let listed = live.post(&tool_call(3, "list_documents", ""));
    let catalog = live.post(r#"{"jsonrpc":"2.0","id":4,"method":"tools/list"}"#);
    assert!(
        began.elapsed() < Duration::from_millis(600),
        "{:?}",
        began.elapsed()
    );
    assert!(ping.contains(r#""inFlight":3"#), "{ping}");
    assert!(listed.contains("finalize_design"), "{listed}");
    assert!(catalog.contains(r#""tools""#), "{catalog}");

    // The two waiters get the same answer once their budget is spent.
    let patience = std::time::Instant::now() + Duration::from_secs(10);
    while !clients.iter().all(|client| client.is_finished()) {
        assert!(
            std::time::Instant::now() < patience,
            "waiters never finished"
        );
        live.clock.advance(Duration::from_secs(4));
        thread::sleep(Duration::from_millis(15));
    }
    for client in clients {
        let reply = client.join().expect("client");
        assert!(reply.starts_with("HTTP/1.1 200"), "{reply}");
        assert!(reply.contains("[DocumentBusy]"), "{reply}");
    }
    drop(release);
    holder.join().expect("holder");
    assert!(
        wait_for(Duration::from_secs(5), || live
            .connections
            .load(Ordering::Acquire)
            == 0),
        "every connection thread ended: {}",
        live.connections.load(Ordering::Acquire)
    );
    assert_eq!(live.documents.in_flight().count(), 0);
    live.stop();
}

// Windows does not report a dropped loopback peer to the queued waiter within
// the budget this test allows; detection there is not verified.
#[test]
#[cfg_attr(windows, ignore = "closed-socket detection is not verified on Windows")]
fn a_socket_that_closed_while_queued_is_never_executed() {
    let live = Live::start(None);
    let (release, holder) = live.hold("finalize_design");

    let mut stream = live.connect();
    let write = tool_call(
        1,
        "add_page",
        &format!(
            r#"{},"operationId":"op-tcp","name":"Late""#,
            document_arg(1)
        ),
    );
    live.send(&mut stream, &write);
    assert!(wait_for(Duration::from_secs(5), || live.waiting() == 1));
    drop(stream);
    assert!(
        wait_for(Duration::from_secs(5), || live.waiting() == 0),
        "the closed socket frees its place in the queue"
    );
    drop(release);
    holder.join().expect("holder");
    assert!(wait_for(Duration::from_secs(5), || live
        .connections
        .load(Ordering::Acquire)
        == 0));

    let mut resolver = live.stop();
    let pages = op_mcp::list_pages_snapshot(&resolver.document_mut(1).state).page_count;
    assert_eq!(pages, 1, "the abandoned write never ran");
}

#[test]
fn idle_connections_above_48_are_logged_as_a_high_water_mark_and_all_are_freed() {
    let root = std::env::temp_dir().join(format!("op-mcp-live-conns-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let live = Live::start(Some(root.join("logs")));
    let idle: Vec<TcpStream> = (0..60).map(|_| live.connect()).collect();
    assert!(wait_for(Duration::from_secs(5), || live
        .connections
        .load(Ordering::Acquire)
        >= 60));
    // 60 idle sockets do not stop a light request from being answered.
    assert!(live
        .post(r#"{"jsonrpc":"2.0","id":2,"method":"ping"}"#)
        .contains("openpencil-mcp"));
    drop(idle);
    assert!(
        wait_for(Duration::from_secs(20), || live
            .connections
            .load(Ordering::Acquire)
            == 0),
        "no connection thread leaked: {}",
        live.connections.load(Ordering::Acquire)
    );
    let log = std::fs::read_to_string(root.join("logs").join("mcp-live.log")).unwrap_or_default();
    assert!(log.contains("connections high water: 49 open"), "{log}");
    live.stop();
    let _ = std::fs::remove_dir_all(root);
}
