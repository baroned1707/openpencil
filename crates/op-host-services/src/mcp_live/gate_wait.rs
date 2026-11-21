//! Taking a turn on a serial resource without waiting forever.
//!
//! A document's gate is a plain mutex held for the whole tool call, which can
//! last minutes on a large document. Callers used to block on it with no
//! deadline, so a handful of retries parked one thread each and the endpoint
//! looked dead. [`acquire`] bounds that wait three ways:
//!
//! * the request's own gate budget (`LiveTiming::gate_budget`, on the
//!   injectable clock): past it the request is refused with `DocumentBusy`;
//! * at most `MAX_WAITERS_PER_SLOT` waiters per resource: a third is refused
//!   at once;
//! * the client: when its socket closes while it waits, the wait ends with
//!   `ClientGone` and nothing runs.
//!
//! The wait is a short poll of `try_lock`, not a parked `lock()`, so none of
//! these checks needs a notification from the holder.

use std::sync::{Mutex, MutexGuard, TryLockError};
use std::time::{Duration, Instant};

use super::error::McpLiveError;
use super::in_flight::{Admission, Slot};
use super::live_timing::LiveTiming;
use super::peer_liveness::PeerLiveness;

/// A turn on a serial resource: the guard of its mutex, which also tells the
/// in-flight registry when the turn is given back.
pub(super) struct Turn<'a, 'b, T> {
    guard: MutexGuard<'a, T>,
    admission: &'b Admission<'b>,
}

impl<T> std::ops::Deref for Turn<'_, '_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.guard
    }
}

impl<T> std::ops::DerefMut for Turn<'_, '_, T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.guard
    }
}

impl<T> Drop for Turn<'_, '_, T> {
    fn drop(&mut self) {
        self.admission.release();
    }
}

/// How often a waiter tries the lock again (and re-reads the clock).
const GATE_POLL: Duration = Duration::from_millis(10);
/// How often a waiter asks whether its client is still connected. Real time:
/// a test clock that stands still must not hide a closed socket.
const PEER_POLL: Duration = Duration::from_millis(250);

/// Take the turn on `mutex` (the resource `slot`) for the request `admission`
/// stands for, giving up at `deadline`.
pub(super) fn acquire<'a, 'b, T>(
    admission: &'b Admission<'b>,
    mutex: &'a Mutex<T>,
    slot: Slot,
    label: &str,
    timing: &LiveTiming,
    deadline: Instant,
    peer: &dyn PeerLiveness,
) -> Result<Turn<'a, 'b, T>, McpLiveError> {
    // A poisoned mutex (a panicked sibling connection) is not a reason to
    // refuse: the data it guards is only a replay log.
    match mutex.try_lock() {
        Ok(guard) => {
            admission.hold(slot, label, Duration::ZERO);
            return Ok(Turn { guard, admission });
        }
        Err(TryLockError::Poisoned(poisoned)) => {
            admission.hold(slot, label, Duration::ZERO);
            return Ok(Turn {
                guard: poisoned.into_inner(),
                admission,
            });
        }
        Err(TryLockError::WouldBlock) => {}
    }
    if let Err(report) = admission.queue(slot, label) {
        admission.registry().note_refusal();
        admission.set_outcome("busy");
        return Err(McpLiveError::DocumentBusy(report));
    }
    let began = timing.now();
    let mut next_peer_check = Instant::now() + PEER_POLL;
    loop {
        std::thread::sleep(GATE_POLL);
        let guard = match mutex.try_lock() {
            Ok(guard) => Some(guard),
            Err(TryLockError::Poisoned(poisoned)) => Some(poisoned.into_inner()),
            Err(TryLockError::WouldBlock) => None,
        };
        let waited = timing.now().saturating_duration_since(began);
        if let Some(guard) = guard {
            admission.hold(slot, label, waited);
            return Ok(Turn { guard, admission });
        }
        if timing.now() >= deadline {
            admission.registry().note_refusal();
            admission.set_outcome("busy");
            return Err(McpLiveError::DocumentBusy(
                admission.busy_report(slot, label),
            ));
        }
        if Instant::now() >= next_peer_check {
            if !peer.peer_open() {
                admission.log_dropped(slot, waited);
                admission.set_outcome("dropped");
                return Err(McpLiveError::ClientGone);
            }
            next_peer_check = Instant::now() + PEER_POLL;
        }
    }
}
