//! Bounded, non-blocking retry of the configured live-MCP port.
//!
//! After a quick quit-and-relaunch the previous instance may still hold the
//! configured port for a moment. Binding then fails with `AddrInUse`; falling
//! back to a random port at once would strand every MCP client that is
//! configured for the saved port. [`McpPortRecovery`] is the small state
//! machine `reconcile_mcp_server_from_settings` consults instead: it keeps the
//! same port for a bounded time, then records a runtime-only fallback. It never
//! sleeps — the event loop wakes at [`McpPortRecovery::next_deadline`] and
//! reconcile makes one bind attempt per wake.

use std::sync::Arc;
use std::time::{Duration, Instant};

/// Source of "now"; injected so tests advance time without sleeping.
pub(crate) type RetryClock = Arc<dyn Fn() -> Instant + Send + Sync>;

#[derive(Clone, Copy, Debug)]
pub(crate) struct RetryPolicy {
    /// Gap between two bind attempts on the configured port.
    pub(crate) interval: Duration,
    /// Total time spent retrying before the random-port fallback is used.
    pub(crate) budget: Duration,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            interval: Duration::from_millis(250),
            budget: Duration::from_secs(5),
        }
    }
}

/// What the caller should do after a bind attempt reported `AddrInUse`.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum InUseOutcome {
    /// First failure on this port: retrying has just started.
    RetryStarted,
    /// Still within the budget: wait for the next attempt.
    RetryLater,
    /// Budget spent: use the random-port fallback.
    GiveUp,
}

struct Waiting {
    port: u16,
    started: Instant,
    next_attempt: Instant,
}

/// A server running on `bound` because `configured` stayed busy. Runtime-only:
/// the saved port setting is never rewritten to `bound`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Fallback {
    pub(crate) configured: u16,
    pub(crate) bound: u16,
}

pub(crate) struct McpPortRecovery {
    policy: RetryPolicy,
    clock: RetryClock,
    waiting: Option<Waiting>,
    fallback: Option<Fallback>,
}

impl Default for McpPortRecovery {
    fn default() -> Self {
        Self::with_clock(RetryPolicy::default(), Arc::new(Instant::now))
    }
}

impl McpPortRecovery {
    pub(crate) fn with_clock(policy: RetryPolicy, clock: RetryClock) -> Self {
        Self {
            policy,
            clock,
            waiting: None,
            fallback: None,
        }
    }

    /// Whether a bind of `port` may be attempted now. `false` while the next
    /// scheduled retry of that same port is still in the future.
    pub(crate) fn attempt_due(&mut self, port: u16) -> bool {
        match &self.waiting {
            Some(waiting) if waiting.port == port => (self.clock)() >= waiting.next_attempt,
            Some(_) => {
                // The wanted port changed (settings edit): the old wait is moot.
                self.waiting = None;
                true
            }
            None => true,
        }
    }

    /// Record an `AddrInUse` failure of `port` and say what happens next.
    pub(crate) fn note_in_use(&mut self, port: u16) -> InUseOutcome {
        let now = (self.clock)();
        match &mut self.waiting {
            Some(waiting) if waiting.port == port => {
                if now.saturating_duration_since(waiting.started) >= self.policy.budget {
                    self.waiting = None;
                    InUseOutcome::GiveUp
                } else {
                    waiting.next_attempt = now + self.policy.interval;
                    InUseOutcome::RetryLater
                }
            }
            _ => {
                self.waiting = Some(Waiting {
                    port,
                    started: now,
                    next_attempt: now + self.policy.interval,
                });
                InUseOutcome::RetryStarted
            }
        }
    }

    /// When the event loop should wake to make the next attempt, if any.
    pub(crate) fn next_deadline(&self) -> Option<Instant> {
        self.waiting.as_ref().map(|waiting| waiting.next_attempt)
    }

    /// Whether a retry is due now (used by the event loop's wake handler).
    pub(crate) fn retry_due(&self) -> bool {
        self.next_deadline()
            .is_some_and(|deadline| (self.clock)() >= deadline)
    }

    pub(crate) fn set_fallback(&mut self, fallback: Fallback) {
        self.fallback = Some(fallback);
    }

    /// `true` when a server on `bound` is the fallback for `configured`.
    pub(crate) fn is_fallback_for(&self, configured: u16, bound: u16) -> bool {
        self.fallback == Some(Fallback { configured, bound })
    }

    /// Drop all runtime recovery state (server stopped or port changed).
    pub(crate) fn reset(&mut self) {
        self.waiting = None;
        self.fallback = None;
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::Mutex;

    /// Manually advanced clock for tests.
    #[derive(Clone)]
    pub(crate) struct FakeClock(Arc<Mutex<Instant>>);

    impl FakeClock {
        pub(crate) fn new() -> Self {
            Self(Arc::new(Mutex::new(Instant::now())))
        }

        pub(crate) fn advance(&self, by: Duration) {
            *self.0.lock().unwrap() += by;
        }

        pub(crate) fn clock(&self) -> RetryClock {
            let shared = Arc::clone(&self.0);
            Arc::new(move || *shared.lock().unwrap())
        }
    }

    fn recovery(clock: &FakeClock) -> McpPortRecovery {
        McpPortRecovery::with_clock(RetryPolicy::default(), clock.clock())
    }

    #[test]
    fn retries_every_interval_then_gives_up_after_the_budget() {
        let time = FakeClock::new();
        let mut recovery = recovery(&time);
        assert!(recovery.attempt_due(3100));
        assert_eq!(recovery.note_in_use(3100), InUseOutcome::RetryStarted);
        assert!(recovery.next_deadline().is_some());

        // Not due until a full interval has passed.
        time.advance(Duration::from_millis(100));
        assert!(!recovery.attempt_due(3100));
        assert!(!recovery.retry_due());
        time.advance(Duration::from_millis(150));
        assert!(recovery.attempt_due(3100));
        assert!(recovery.retry_due());

        // 19 more failing attempts every 250 ms reach the 5 s budget.
        let mut elapsed = 250;
        loop {
            assert_eq!(recovery.note_in_use(3100), InUseOutcome::RetryLater);
            time.advance(Duration::from_millis(250));
            elapsed += 250;
            if elapsed >= 5000 {
                break;
            }
        }
        assert_eq!(recovery.note_in_use(3100), InUseOutcome::GiveUp);
        assert!(recovery.next_deadline().is_none());
    }

    #[test]
    fn changing_the_wanted_port_discards_the_pending_wait() {
        let time = FakeClock::new();
        let mut recovery = recovery(&time);
        recovery.note_in_use(3100);
        assert!(recovery.attempt_due(3200));
        assert!(recovery.next_deadline().is_none());
    }

    #[test]
    fn fallback_is_remembered_per_configured_port_until_reset() {
        let time = FakeClock::new();
        let mut recovery = recovery(&time);
        recovery.set_fallback(Fallback {
            configured: 3100,
            bound: 51000,
        });
        assert!(recovery.is_fallback_for(3100, 51000));
        assert!(!recovery.is_fallback_for(3200, 51000));
        recovery.reset();
        assert!(!recovery.is_fallback_for(3100, 51000));
    }
}

#[cfg(test)]
#[path = "mcp_port_retry_app_tests.rs"]
mod app_tests;
