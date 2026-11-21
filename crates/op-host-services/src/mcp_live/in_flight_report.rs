//! What the in-flight registry says, in the three places it is read.
//!
//! [`describe_in_flight`] is the one pure reading of the registry: per serial
//! resource, which tool runs and for how long, and how many requests wait.
//! `list_documents` shows it per document, `ping` shows the total, and the
//! watchdog turns it into log lines. Nothing here touches a lock or a file, so
//! it is tested with plain values.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use op_editor_core::DocumentId;

use super::in_flight::{slot_text, InFlight, InFlightView, RequestState, Slot};
use crate::mcp_serve::document_listing::{listings_json, DocumentListing};

/// A request still running at this age is logged (then every [`STILL_RUNNING_EVERY`]).
pub(super) const STILL_RUNNING_FIRST: Duration = Duration::from_secs(30);
pub(super) const STILL_RUNNING_EVERY: Duration = Duration::from_secs(60);
/// `DocumentBusy` refusals are summed over this window.
pub(super) const REFUSAL_WINDOW: Duration = Duration::from_secs(60);

/// The request running on one serial resource.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct RunningNow {
    pub(super) tool: String,
    pub(super) seconds: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct SlotActivity {
    pub(super) running: Option<RunningNow>,
    pub(super) waiting: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct InFlightSummary {
    pub(super) by_slot: HashMap<Slot, SlotActivity>,
    /// Every heavy request in flight, including those between turns.
    pub(super) total: usize,
}

/// Fold the registry into per-resource activity.
pub(super) fn describe_in_flight(views: &[InFlightView], now: Instant) -> InFlightSummary {
    let mut summary = InFlightSummary {
        total: views.len(),
        ..InFlightSummary::default()
    };
    for view in views {
        let Some(slot) = view.slot else { continue };
        let activity = summary.by_slot.entry(slot).or_default();
        match view.state {
            RequestState::Waiting => activity.waiting += 1,
            RequestState::Running => {
                activity.running = Some(RunningNow {
                    tool: view.tool.clone(),
                    seconds: view
                        .running_since
                        .map_or(0, |since| now.saturating_duration_since(since).as_secs()),
                });
            }
        }
    }
    summary
}

/// The `list_documents` result. A document with nothing running or waiting
/// gets no extra keys, and when no document has any the text is exactly
/// `listings_json`'s, so a quiet server answers byte for byte as before.
pub(super) fn listings_json_with_activity(
    open: &[DocumentListing],
    summary: &InFlightSummary,
) -> String {
    let busy = |id: DocumentId| summary.by_slot.get(&Slot::Document(id));
    if !open.iter().any(|listing| busy(listing.id).is_some()) {
        return listings_json(open);
    }
    let mut rows: Vec<serde_json::Value> =
        serde_json::from_str(&listings_json(open)).unwrap_or_default();
    for (row, listing) in rows.iter_mut().zip(open) {
        let Some(activity) = busy(listing.id) else {
            continue;
        };
        let Some(object) = row.as_object_mut() else {
            continue;
        };
        if let Some(running) = &activity.running {
            object.insert(
                "running".to_string(),
                serde_json::json!({ "tool": running.tool, "seconds": running.seconds }),
            );
        }
        if activity.waiting > 0 {
            object.insert("waiting".to_string(), serde_json::json!(activity.waiting));
        }
    }
    serde_json::Value::Array(rows).to_string()
}

/// What the watchdog remembers between ticks.
#[derive(Default)]
pub(super) struct WatchdogState {
    /// When each long request was last reported, by registry id.
    reported: HashMap<u64, Instant>,
    /// When the refusal count was last reported.
    last_refusal_report: Option<Instant>,
}

/// The lines one watchdog tick writes, and how many refusals they account for.
pub(super) struct WatchdogOutput {
    pub(super) lines: Vec<String>,
    pub(super) refusals_reported: u64,
}

/// Pure watchdog step: a request holding a turn for 30 s is reported, then
/// again every 60 s; the refusals counted so far are reported once a minute.
pub(super) fn watchdog_step(
    state: &mut WatchdogState,
    views: &[InFlightView],
    now: Instant,
    pending_refusals: u64,
) -> WatchdogOutput {
    let mut lines = Vec::new();
    let mut alive = HashSet::new();
    for view in views {
        let (Some(slot), Some(since)) = (view.slot, view.running_since) else {
            continue;
        };
        if view.state != RequestState::Running {
            continue;
        }
        alive.insert(view.id);
        let age = now.saturating_duration_since(since);
        let due = match state.reported.get(&view.id) {
            None => age >= STILL_RUNNING_FIRST,
            Some(last) => now.saturating_duration_since(*last) >= STILL_RUNNING_EVERY,
        };
        if due {
            state.reported.insert(view.id, now);
            lines.push(format!(
                "STILL RUNNING tool={} {} for {} s thread={}",
                view.tool,
                slot_text(slot),
                age.as_secs(),
                view.thread
            ));
        }
    }
    state.reported.retain(|id, _| alive.contains(id));
    // Refusals are summed per minute: a window opens at the first tick and
    // closes with the first report after a minute; a quiet window just stays
    // open, so the first refusals after a quiet spell are reported promptly.
    let window_start = *state.last_refusal_report.get_or_insert(now);
    let mut refusals_reported = 0;
    if pending_refusals > 0 && now.saturating_duration_since(window_start) >= REFUSAL_WINDOW {
        state.last_refusal_report = Some(now);
        lines.push(format!(
            "DocumentBusy refusals: {pending_refusals} in the last minute"
        ));
        refusals_reported = pending_refusals;
    }
    WatchdogOutput {
        lines,
        refusals_reported,
    }
}

impl InFlight {
    /// One watchdog tick: write what [`watchdog_step`] decided.
    pub(super) fn watchdog_tick(&self, state: &mut WatchdogState, now: Instant) {
        let output = watchdog_step(state, &self.views(), now, self.pending_refusals());
        for line in &output.lines {
            self.log().line(line);
        }
        if output.refusals_reported > 0 {
            self.forget_refusals(output.refusals_reported);
        }
    }

    pub(super) fn summary(&self, now: Instant) -> InFlightSummary {
        describe_in_flight(&self.views(), now)
    }
}
