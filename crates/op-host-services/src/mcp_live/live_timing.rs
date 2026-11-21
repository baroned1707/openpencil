//! The clock and wait budgets the live server's two halves agree on, and the
//! request channel that carries them to the connection threads.
//!
//! A request's deadline is computed by the connection thread from this clock
//! and compared by the UI pump against the SAME clock, so a test can move time
//! with one handle instead of sleeping through a 15 s budget.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{SendError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use op_editor_core::DocumentId;

use super::{DocumentListing, UiRequest};
use crate::mcp_serve::document_nonce::LaunchNonce;

/// How long a caller keeps waiting for the answer of a request the UI thread
/// has already started, after its own budget ran out. Bounded so a UI thread
/// stuck INSIDE an apply cannot hold the connection forever.
pub(super) const STARTED_GRACE: Duration = Duration::from_secs(2);

/// How long a heavy request may wait for its document's turn before it is
/// refused with `DocumentBusy`. One budget per request, taken before any turn.
pub(super) const GATE_BUDGET: Duration = Duration::from_secs(10);

/// Source of "now". A plain function so a test can supply its own time.
pub trait Clock: Send + Sync + 'static {
    fn now(&self) -> Instant;
}

/// The real clock.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Instant {
        Instant::now()
    }
}

#[derive(Clone)]
pub(super) struct LiveTiming {
    clock: Arc<dyn Clock>,
    /// How long a caller waits for the UI thread to start a request.
    pub(super) ack_budget: Duration,
    /// How long it keeps waiting once the UI thread has started one.
    pub(super) grace: Duration,
    /// Times a caller found its request already started and waited the grace.
    grace_waits: Arc<AtomicUsize>,
    /// How long a request waits for a document's turn.
    pub(super) gate_budget: Duration,
}

impl LiveTiming {
    pub(super) fn new(clock: Arc<dyn Clock>, ack_budget: Duration, grace: Duration) -> Self {
        Self {
            clock,
            ack_budget,
            grace,
            grace_waits: Arc::new(AtomicUsize::new(0)),
            gate_budget: GATE_BUDGET,
        }
    }

    /// The absolute moment a request arriving now must have its turn by.
    pub(super) fn gate_deadline(&self) -> Instant {
        self.now() + self.gate_budget
    }

    pub(super) fn system() -> Self {
        Self::new(Arc::new(SystemClock), super::UI_ACK_TIMEOUT, STARTED_GRACE)
    }

    pub(super) fn with_clock(clock: Arc<dyn Clock>) -> Self {
        Self::new(clock, super::UI_ACK_TIMEOUT, STARTED_GRACE)
    }

    pub(super) fn now(&self) -> Instant {
        self.clock.now()
    }

    /// The absolute deadline of a request sent now.
    pub(super) fn deadline(&self) -> Instant {
        self.now() + self.ack_budget
    }

    pub(super) fn note_grace_wait(&self) {
        self.grace_waits.fetch_add(1, Ordering::SeqCst);
    }

    #[cfg(test)]
    pub(super) fn grace_waits(&self) -> usize {
        self.grace_waits.load(Ordering::SeqCst)
    }
}

/// The connection side of the request queue: the channel to the UI pump plus
/// the timing every request on it is held to.
#[derive(Clone)]
pub(super) struct UiSender {
    tx: Sender<UiRequest>,
    timing: LiveTiming,
    /// This launch's document-id nonce: stamped on every listing the
    /// connection threads read, and demanded of every full id they accept.
    nonce: LaunchNonce,
    /// The file label of every document the server has seen listed, for the
    /// messages that name a busy document without a round trip to the UI.
    labels: Arc<Mutex<HashMap<DocumentId, String>>>,
}

impl UiSender {
    pub(super) fn new(tx: Sender<UiRequest>, timing: LiveTiming) -> Self {
        Self {
            tx,
            timing,
            nonce: crate::mcp_serve::document_nonce::launch_nonce(),
            labels: Arc::default(),
        }
    }

    /// Remember the labels of freshly listed documents.
    pub(super) fn note_labels(&self, open: &[DocumentListing]) {
        let mut labels = self.labels.lock().unwrap_or_else(|p| p.into_inner());
        labels.clear();
        labels.extend(
            open.iter()
                .map(|listing| (listing.id, listing.label.clone())),
        );
    }

    /// The label of `document` as last listed, else its spoken id.
    pub(super) fn label_of(&self, document: DocumentId) -> String {
        let labels = self.labels.lock().unwrap_or_else(|p| p.into_inner());
        labels.get(&document).cloned().unwrap_or_else(|| {
            crate::mcp_serve::document_address::format_spoken_id(document, Some(self.nonce))
        })
    }

    /// The same queue naming its documents with `nonce` (a restart in a test).
    pub(super) fn with_nonce(mut self, nonce: LaunchNonce) -> Self {
        self.nonce = nonce;
        self
    }

    pub(super) fn nonce(&self) -> LaunchNonce {
        self.nonce
    }

    /// `Err(())` when the pump is gone (the editor is shutting down).
    pub(super) fn send(&self, request: UiRequest) -> Result<(), ()> {
        self.tx.send(request).map_err(|_: SendError<UiRequest>| ())
    }

    pub(super) fn timing(&self) -> &LiveTiming {
        &self.timing
    }
}

/// A queue on the real clock.
impl From<Sender<UiRequest>> for UiSender {
    fn from(tx: Sender<UiRequest>) -> Self {
        Self::new(tx, LiveTiming::system())
    }
}

/// A new queue: the connection side and the pump's receiving end.
#[cfg(test)]
pub(super) fn channel(timing: LiveTiming) -> (UiSender, std::sync::mpsc::Receiver<UiRequest>) {
    let (tx, rx) = std::sync::mpsc::channel();
    (UiSender::new(tx, timing), rx)
}
