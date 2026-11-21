//! Harness for the tests of the bounded wait on a document's turn: a document
//! held by a fake slow tool, a stub UI thread that answers everything else,
//! and a clock the test moves by hand.

use super::gate_wait::Turn;
use super::in_flight::{RequestState, Slot};
use super::live_timing::channel;
use super::operation_log::OperationLog;
use super::peer_liveness::{AlwaysOpen, PeerLiveness};
use super::test_support::*;
use super::*;
use std::time::Instant as RealInstant;

/// A client whose connection the test can close.
pub(super) struct FlagPeer(pub(super) Arc<AtomicBool>);

impl PeerLiveness for FlagPeer {
    fn peer_open(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

/// A fake slow tool: it holds a document's turn, registered like a real call,
/// until the test lets it go.
pub(super) struct Holder {
    release: Option<mpsc::Sender<()>>,
    join: Option<thread::JoinHandle<()>>,
}

impl Holder {
    pub(super) fn release(&mut self) {
        drop(self.release.take());
        if let Some(join) = self.join.take() {
            join.join().expect("holder thread");
        }
    }
}

impl Drop for Holder {
    fn drop(&mut self) {
        self.release();
    }
}

pub(super) struct Stall {
    pub(super) clock: TestClock,
    pub(super) documents: Arc<LiveDocuments>,
    pub(super) link: UiSender,
    ui: thread::JoinHandle<UiRun>,
}

impl Stall {
    pub(super) fn new(resolver: TestResolver) -> Self {
        Self::with_documents(resolver, LiveDocuments::default())
    }

    pub(super) fn with_documents(resolver: TestResolver, documents: LiveDocuments) -> Self {
        let clock = TestClock::new();
        let (link, queue) = channel(clock.timing());
        Self {
            ui: spawn_ui(queue, resolver, None),
            clock,
            documents: Arc::new(documents),
            link,
        }
    }

    /// Stop the stub UI thread and return what it saw.
    pub(super) fn finish(self) -> UiRun {
        drop(self.link);
        self.ui.join().expect("ui thread")
    }

    /// Hold document `document` as a running `tool`.
    pub(super) fn hold(&self, document: u64, tool: &str) -> Holder {
        let documents = Arc::clone(&self.documents);
        let link = self.link.clone();
        let tool = tool.to_string();
        let (held_tx, held_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel::<()>();
        let join = thread::spawn(move || {
            let id = DocumentId(document);
            let heavy = documents
                .in_flight()
                .begin(&tool, link.timing())
                .expect("admitted");
            let gate = documents.gate(id);
            let turn: Turn<'_, '_, OperationLog> = document_gates::acquire_gate(
                &gate,
                &heavy,
                id,
                "doc",
                link.timing(),
                link.timing().gate_deadline(),
                &AlwaysOpen,
            )
            .expect("the document was free");
            held_tx.send(()).expect("tell the test");
            let _ = release_rx.recv();
            drop(turn);
        });
        held_rx.recv().expect("held");
        Holder {
            release: Some(release_tx),
            join: Some(join),
        }
    }

    /// POST `body` to `/mcp` on its own thread.
    pub(super) fn post(&self, body: &str) -> thread::JoinHandle<String> {
        let documents = Arc::clone(&self.documents);
        let link = self.link.clone();
        let body = body.to_string();
        thread::spawn(move || serve_one_via("/mcp", "", &body, &documents, &link))
    }

    /// Like [`Stall::post`] for a client the test can disconnect.
    pub(super) fn post_with_peer(
        &self,
        body: &str,
        peer: &Arc<AtomicBool>,
    ) -> thread::JoinHandle<String> {
        let documents = Arc::clone(&self.documents);
        let link = self.link.clone();
        let body = body.to_string();
        let peer = Arc::clone(peer);
        thread::spawn(move || {
            let admission = LiveAdmission::new("tok".to_string(), TEST_PORT);
            let quit_flag = AtomicBool::new(false);
            let wake_ui: UiWake = Arc::new(|| {});
            let identity = Mutex::new(None);
            let request = format!(
                "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{TEST_PORT}\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
            let mut stream = MockStream::new(request);
            connection::serve_connection_with_peer(
                &mut stream,
                &FlagPeer(peer),
                &link,
                &admission,
                &documents,
                &quit_flag,
                &wake_ui,
                &identity,
            )
            .expect("served");
            stream.response()
        })
    }

    /// Answer `list_documents` once so the server knows the file labels.
    pub(super) fn learn_labels(&self) {
        let reply = serve_one_via(
            "/mcp",
            "",
            &tool_call(1, "list_documents", ""),
            &self.documents,
            &self.link,
        );
        assert!(!is_error(&reply), "{reply}");
    }

    /// How many requests wait for `document`'s turn.
    pub(super) fn waiting_on(&self, document: u64) -> usize {
        self.documents
            .in_flight()
            .views()
            .iter()
            .filter(|view| {
                view.state == RequestState::Waiting
                    && view.slot == Some(Slot::Document(DocumentId(document)))
            })
            .count()
    }

    /// Move the clock until `done` holds (a stuck call only ends when time does).
    pub(super) fn advance_until(&self, step: Duration, mut done: impl FnMut() -> bool) {
        let patience = RealInstant::now() + Duration::from_secs(10);
        while !done() {
            assert!(RealInstant::now() < patience, "never finished");
            self.clock.advance(step);
            thread::sleep(Duration::from_millis(15));
        }
    }
}

/// Poll `condition` for up to `limit` of real time.
pub(super) fn wait_for(limit: Duration, mut condition: impl FnMut() -> bool) -> bool {
    let until = RealInstant::now() + limit;
    while RealInstant::now() < until {
        if condition() {
            return true;
        }
        thread::sleep(Duration::from_millis(5));
    }
    condition()
}
