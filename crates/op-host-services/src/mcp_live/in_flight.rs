//! The registry of heavy MCP requests that are in flight.
//!
//! A heavy request is a `tools/call` other than `list_documents`: it takes a
//! document's turn (its gate) or the file lock and may run for minutes. The
//! registry exists for three reasons:
//!
//! * it caps the work: at most [`MAX_HEAVY_IN_FLIGHT`] heavy requests exist at
//!   once and at most [`MAX_WAITERS_PER_SLOT`] wait for one document's turn,
//!   so a stuck document can never queue an unbounded number of threads;
//! * it says who holds a document's turn, so a refused request can name the
//!   tool that is in its way (`BusyReport`);
//! * it is the one place `list_documents`, `ping` and the watchdog log read
//!   "what is the server doing" from (`in_flight_report`).
//!
//! Every method takes one short mutex over a small `Vec`; nothing blocks while
//! it is held and no file is written under it.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

use op_editor_core::DocumentId;

use super::error::{BusyReport, McpLiveError, RunningTool};
use super::live_log::McpLog;
use super::live_timing::LiveTiming;
use crate::mcp_serve::document_address::format_document_id;

/// Heavy requests in flight or waiting, server-wide. One more is refused at once.
pub(super) const MAX_HEAVY_IN_FLIGHT: usize = 48;
/// Requests allowed to wait for one document's turn (the holder is not counted).
pub(super) const MAX_WAITERS_PER_SLOT: usize = 2;
/// A wait for a turn longer than this is logged when the turn arrives.
pub(super) const SLOW_WAIT: Duration = Duration::from_secs(2);
/// A request that took longer than this is logged when it ends.
pub(super) const SLOW_RUN: Duration = Duration::from_secs(5);

/// A serial resource a heavy request takes its turn on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Slot {
    /// One document's gate.
    Document(DocumentId),
    /// The lock that serializes edits of `.op` files on disk (`filePath`).
    Files,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RequestState {
    /// Queued for a turn on `slot`.
    Waiting,
    /// Executing. With a `slot` it holds that turn.
    Running,
}

/// A copy of one registry entry, taken under the mutex and read outside it.
#[derive(Debug, Clone)]
pub(super) struct InFlightView {
    pub(super) id: u64,
    pub(super) tool: String,
    pub(super) label: String,
    pub(super) state: RequestState,
    pub(super) slot: Option<Slot>,
    /// When it took its turn (its work started), on the server's clock.
    pub(super) running_since: Option<Instant>,
    /// The same moment as a time of day, for messages a person reads.
    pub(super) running_wall: Option<SystemTime>,
    pub(super) waited: Duration,
    pub(super) thread: String,
}

#[derive(Default)]
pub(super) struct InFlight {
    entries: Mutex<Vec<InFlightView>>,
    next_id: AtomicU64,
    /// Refusals since the watchdog last reported them.
    refusals: AtomicU64,
    log: McpLogHandle,
}

/// `Default` for the log: off.
struct McpLogHandle(McpLog);

impl Default for McpLogHandle {
    fn default() -> Self {
        Self(McpLog::disabled())
    }
}

impl InFlight {
    pub(super) fn with_log(log: McpLog) -> Self {
        Self {
            log: McpLogHandle(log),
            ..Self::default()
        }
    }

    pub(super) fn log(&self) -> &McpLog {
        &self.log.0
    }

    fn entries(&self) -> std::sync::MutexGuard<'_, Vec<InFlightView>> {
        self.entries.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Admit one heavy request, or refuse it at once when the server already
    /// has [`MAX_HEAVY_IN_FLIGHT`] of them.
    pub(super) fn begin<'a>(
        &'a self,
        tool: &str,
        timing: &LiveTiming,
    ) -> Result<Admission<'a>, McpLiveError> {
        let mut entries = self.entries();
        if entries.len() >= MAX_HEAVY_IN_FLIGHT {
            let in_flight = entries.len();
            drop(entries);
            self.note_refusal();
            return Err(McpLiveError::DocumentBusy(BusyReport {
                label: "the editor".to_string(),
                running: None,
                saturated: Some(in_flight),
            }));
        }
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let now = timing.now();
        entries.push(InFlightView {
            id,
            tool: tool.to_string(),
            label: String::new(),
            state: RequestState::Running,
            slot: None,
            running_since: None,
            running_wall: None,
            waited: Duration::ZERO,
            thread: thread_name(),
        });
        Ok(Admission {
            registry: self,
            id,
            tool: tool.to_string(),
            timing: timing.clone(),
            started: now,
            outcome: Mutex::new("unknown"),
            document: Mutex::new(None),
            behind: Mutex::new(None),
        })
    }

    /// A copy of every entry.
    pub(super) fn views(&self) -> Vec<InFlightView> {
        self.entries().clone()
    }

    /// How many heavy requests are in flight or waiting.
    pub(super) fn count(&self) -> usize {
        self.entries().len()
    }

    pub(super) fn note_refusal(&self) {
        self.refusals.fetch_add(1, Ordering::Relaxed);
    }

    pub(super) fn pending_refusals(&self) -> u64 {
        self.refusals.load(Ordering::Relaxed)
    }

    pub(super) fn forget_refusals(&self, reported: u64) {
        self.refusals.fetch_sub(reported, Ordering::Relaxed);
    }

    /// The request that holds `slot`, from a copy of the entries.
    fn holder_of(
        views: &[InFlightView],
        slot: Slot,
        except: u64,
        now: Instant,
    ) -> Option<RunningTool> {
        views
            .iter()
            .find(|view| {
                view.id != except && view.state == RequestState::Running && view.slot == Some(slot)
            })
            .map(|view| RunningTool {
                tool: view.tool.clone(),
                started: view
                    .running_wall
                    .map(crate::clock_time::clock_time)
                    .unwrap_or_default(),
                seconds: view
                    .running_since
                    .map_or(0, |since| now.saturating_duration_since(since).as_secs()),
            })
    }
}

fn thread_name() -> String {
    let current = std::thread::current();
    match current.name() {
        Some(name) => format!("{name}/{:?}", current.id()),
        None => format!("{:?}", current.id()),
    }
}

/// One admitted heavy request. Dropping it removes it from the registry and
/// logs it when it took long.
pub(super) struct Admission<'a> {
    registry: &'a InFlight,
    id: u64,
    tool: String,
    timing: LiveTiming,
    started: Instant,
    outcome: Mutex<&'static str>,
    document: Mutex<Option<DocumentId>>,
    /// The tool that held the turn when this request queued, for the log.
    behind: Mutex<Option<String>>,
}

impl Admission<'_> {
    pub(super) fn registry(&self) -> &InFlight {
        self.registry
    }

    /// What the request ended with, for the log line of a slow request.
    pub(super) fn set_outcome(&self, outcome: &'static str) {
        *self.outcome.lock().unwrap_or_else(|p| p.into_inner()) = outcome;
    }

    /// Queue for a turn on `slot`. A full queue is refused at once with the
    /// report of what holds the turn.
    pub(super) fn queue(&self, slot: Slot, label: &str) -> Result<(), BusyReport> {
        let now = self.timing.now();
        let mut entries = self.registry.entries();
        let waiting = entries
            .iter()
            .filter(|view| {
                view.id != self.id && view.state == RequestState::Waiting && view.slot == Some(slot)
            })
            .count();
        let running = InFlight::holder_of(&entries, slot, self.id, now);
        if waiting >= MAX_WAITERS_PER_SLOT {
            return Err(BusyReport {
                label: label.to_string(),
                running,
                saturated: None,
            });
        }
        if let Some(view) = entries.iter_mut().find(|view| view.id == self.id) {
            view.state = RequestState::Waiting;
            view.slot = Some(slot);
            view.label = label.to_string();
        }
        drop(entries);
        *self.behind.lock().unwrap_or_else(|p| p.into_inner()) = running.map(|r| r.tool);
        if let Slot::Document(document) = slot {
            *self.document.lock().unwrap_or_else(|p| p.into_inner()) = Some(document);
        }
        Ok(())
    }

    /// What holds `slot` right now, for the refusal of a request that waited
    /// out its budget.
    pub(super) fn busy_report(&self, slot: Slot, label: &str) -> BusyReport {
        let now = self.timing.now();
        let entries = self.registry.entries();
        BusyReport {
            label: label.to_string(),
            running: InFlight::holder_of(&entries, slot, self.id, now),
            saturated: None,
        }
    }

    /// The turn on `slot` is this request's now. `waited` is how long it queued.
    pub(super) fn hold(&self, slot: Slot, label: &str, waited: Duration) {
        let now = self.timing.now();
        {
            let mut entries = self.registry.entries();
            if let Some(view) = entries.iter_mut().find(|view| view.id == self.id) {
                view.state = RequestState::Running;
                view.slot = Some(slot);
                view.label = label.to_string();
                view.running_since = Some(now);
                view.running_wall = Some(SystemTime::now());
                view.waited += waited;
            }
        }
        if let Slot::Document(document) = slot {
            *self.document.lock().unwrap_or_else(|p| p.into_inner()) = Some(document);
        }
        if waited >= SLOW_WAIT {
            let behind = self.behind.lock().unwrap_or_else(|p| p.into_inner()).take();
            self.registry.log().line(&format!(
                "WAITED tool={} {} waited={} s{}",
                self.tool,
                slot_text(slot),
                waited.as_secs(),
                behind.map_or_else(String::new, |tool| format!(" behind={tool}")),
            ));
        }
    }

    /// The turn is given back; the request carries on without one.
    pub(super) fn release(&self) {
        let mut entries = self.registry.entries();
        if let Some(view) = entries.iter_mut().find(|view| view.id == self.id) {
            view.state = RequestState::Running;
            view.slot = None;
            view.running_since = None;
            view.running_wall = None;
        }
    }

    /// A request whose client left while it queued: logged, never run.
    pub(super) fn log_dropped(&self, slot: Slot, waited: Duration) {
        self.registry.log().line(&format!(
            "DROPPED tool={} {} client closed after waiting {} s; not executed",
            self.tool,
            slot_text(slot),
            waited.as_secs()
        ));
    }
}

impl Drop for Admission<'_> {
    fn drop(&mut self) {
        let total = self.timing.now().saturating_duration_since(self.started);
        let waited = {
            let mut entries = self.registry.entries();
            let waited = entries
                .iter()
                .find(|view| view.id == self.id)
                .map_or(Duration::ZERO, |view| view.waited);
            entries.retain(|view| view.id != self.id);
            waited
        };
        if total >= SLOW_RUN {
            let document = *self.document.lock().unwrap_or_else(|p| p.into_inner());
            let outcome = *self.outcome.lock().unwrap_or_else(|p| p.into_inner());
            self.registry.log().line(&format!(
                "SLOW tool={} {} total={} s waited={} s outcome={outcome}",
                self.tool,
                document.map_or_else(
                    || "doc=-".to_string(),
                    |id| format!("doc={}", format_document_id(id))
                ),
                total.as_secs(),
                waited.as_secs(),
            ));
        }
    }
}

/// `doc=d2` or `slot=files`, for a log line.
pub(super) fn slot_text(slot: Slot) -> String {
    match slot {
        Slot::Document(document) => format!("doc={}", format_document_id(document)),
        Slot::Files => "slot=files".to_string(),
    }
}
