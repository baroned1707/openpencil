//! One serial queue per document.
//!
//! The server used to serialize every stateful call behind ONE lock, so an
//! agent working in one document made every other agent wait. Each document
//! now has its own gate: calls to different documents run at the same time,
//! calls to one document run one after another. The gate also owns that
//! document's [`OperationLog`], so "check the log, run the call, record the
//! response" happens under the lock a retry would have to wait for.

use std::collections::HashMap;
use std::time::Instant;

use super::*;
use gate_wait::Turn;
use in_flight::{Admission, InFlight, Slot};
use live_log::McpLog;
use operation_log::OperationLog;
use peer_liveness::PeerLiveness;

/// A document's gate: holding its guard is holding the document's queue slot.
pub(super) type DocumentGate = Mutex<OperationLog>;

#[derive(Default)]
pub(super) struct LiveDocuments {
    gates: Mutex<HashMap<DocumentId, Arc<DocumentGate>>>,
    /// Serializes calls that edit a `.op` file on disk (`filePath`), which
    /// belong to no open document but are still read-modify-write.
    files: Mutex<()>,
    /// The heavy requests in flight or waiting, and the log they report to.
    in_flight: InFlight,
}

impl LiveDocuments {
    /// Documents whose in-flight requests report to `log`.
    pub(super) fn with_log(log: McpLog) -> Self {
        Self {
            in_flight: InFlight::with_log(log),
            ..Self::default()
        }
    }

    pub(super) fn in_flight(&self) -> &InFlight {
        &self.in_flight
    }

    /// The gate for `id`, created on first use.
    pub(super) fn gate(&self, id: DocumentId) -> Arc<DocumentGate> {
        let mut gates = self.gates.lock().unwrap_or_else(|p| p.into_inner());
        Arc::clone(gates.entry(id).or_default())
    }

    /// Drop the gate of a document that turned out not to exist, so a client
    /// probing made-up ids cannot grow the map.
    pub(super) fn forget(&self, id: DocumentId) {
        self.gates
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(&id);
    }

    #[cfg(test)]
    pub(super) fn gate_count(&self) -> usize {
        self.gates.lock().unwrap_or_else(|p| p.into_inner()).len()
    }

    /// The lock a `filePath` call holds, taken within `deadline` like a gate.
    pub(super) fn acquire_files<'a, 'b>(
        &'a self,
        admission: &'b Admission<'b>,
        timing: &LiveTiming,
        deadline: Instant,
        peer: &dyn PeerLiveness,
    ) -> Result<Turn<'a, 'b, ()>, McpLiveError> {
        gate_wait::acquire(
            admission,
            &self.files,
            Slot::Files,
            "files on disk",
            timing,
            deadline,
            peer,
        )
    }
}

/// Take a document's turn within `deadline`, or say why not (see `gate_wait`).
pub(super) fn acquire_gate<'a, 'b>(
    gate: &'a DocumentGate,
    admission: &'b Admission<'b>,
    document: DocumentId,
    label: &str,
    timing: &LiveTiming,
    deadline: Instant,
    peer: &dyn PeerLiveness,
) -> Result<Turn<'a, 'b, OperationLog>, McpLiveError> {
    gate_wait::acquire(
        admission,
        gate,
        Slot::Document(document),
        label,
        timing,
        deadline,
        peer,
    )
}

/// The body a REST route answers `503` with when a turn is refused.
pub(super) fn busy_rest_body(error: &McpLiveError) -> String {
    crate::mcp_serve::rest_error_body(&format!("[DocumentBusy] {error}"))
}

/// Lock a gate, tolerating a poisoned mutex (a panicked sibling connection)
/// rather than cascading the panic. Production code waits through
/// [`acquire_gate`] instead; tests hold a gate with this.
#[cfg(test)]
pub(super) fn lock_gate(gate: &DocumentGate) -> std::sync::MutexGuard<'_, OperationLog> {
    gate.lock().unwrap_or_else(|p| p.into_inner())
}
