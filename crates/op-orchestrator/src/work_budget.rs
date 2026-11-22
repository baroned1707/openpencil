//! A cooperative time and size budget for work that runs on a request thread.
//!
//! The live MCP server runs the write-time scans and `finalize_design` on the
//! connection thread of the request. On a very large page that work can take
//! minutes, and the document's gate stays held the whole time. A [`Budget`]
//! lets the scans and repair loops stop themselves: they call [`tick`] with the
//! nodes they visit (the clock is read once per [`CHECK_EVERY_NODES`] nodes) and
//! [`check`] before each whole-page step, and they stop once the deadline is
//! past. Nothing is interrupted: a step that already started runs to its end,
//! so the overshoot is at most one step.
//!
//! The budget is ambient (a thread-local installed by [`with_budget`]) so deep
//! helpers do not need a new parameter. Code that runs without an installed
//! budget is never limited: [`tick`] and [`check`] answer "keep going".
//!
//! The clock is injectable ([`Budget::with_clock`]) so tests expire a budget
//! without sleeping.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

/// How many counted nodes pass between two clock reads.
pub const CHECK_EVERY_NODES: usize = 256;

/// Default budget of the write-time design feedback, per request.
pub const FEEDBACK_BUDGET: Duration = Duration::from_secs(8);

/// Default budget of `finalize_design`, per request.
pub const FINALIZE_BUDGET: Duration = Duration::from_secs(20);

/// Where and when a budget ran out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stopped {
    /// The stage that was running ([`Budget::set_stage`]).
    pub stage: String,
    /// Time since the budget started, when the stop was noticed.
    pub elapsed: Duration,
}

/// A deadline plus a node counter. Single-threaded (`Cell`s): it belongs to
/// the request thread that created it.
pub struct Budget {
    limit: Duration,
    /// Time since this budget started.
    elapsed: Box<dyn Fn() -> Duration>,
    nodes: Cell<usize>,
    since_clock_read: Cell<usize>,
    stage: RefCell<String>,
    stopped: RefCell<Option<Stopped>>,
}

impl Budget {
    /// A budget of `limit` on the real clock, starting now.
    pub fn new(limit: Duration) -> Self {
        let started = Instant::now();
        Self::with_clock(limit, move || started.elapsed())
    }

    /// A budget of `limit` measured by `elapsed` (time since the start).
    pub fn with_clock(limit: Duration, elapsed: impl Fn() -> Duration + 'static) -> Self {
        Self {
            limit,
            elapsed: Box::new(elapsed),
            nodes: Cell::new(0),
            since_clock_read: Cell::new(0),
            stage: RefCell::new(String::new()),
            stopped: RefCell::new(None),
        }
    }

    pub fn limit(&self) -> Duration {
        self.limit
    }

    /// Name the stage that runs next; a stop reports the last name set.
    pub fn set_stage(&self, stage: impl Into<String>) {
        *self.stage.borrow_mut() = stage.into();
    }

    /// Count `nodes` visited nodes; read the clock once [`CHECK_EVERY_NODES`]
    /// have passed since the last read. `true` while the work may go on.
    pub fn tick(&self, nodes: usize) -> bool {
        if self.is_stopped() {
            return false;
        }
        self.nodes.set(self.nodes.get().saturating_add(nodes));
        let since = self.since_clock_read.get().saturating_add(nodes);
        if since < CHECK_EVERY_NODES {
            self.since_clock_read.set(since);
            return true;
        }
        self.since_clock_read.set(0);
        self.check()
    }

    /// Read the clock now. `true` while the work may go on. Once it answers
    /// `false` it keeps answering `false` and records where it stopped.
    pub fn check(&self) -> bool {
        if self.is_stopped() {
            return false;
        }
        let elapsed = (self.elapsed)();
        if elapsed <= self.limit {
            return true;
        }
        *self.stopped.borrow_mut() = Some(Stopped {
            stage: self.stage.borrow().clone(),
            elapsed,
        });
        false
    }

    pub fn is_stopped(&self) -> bool {
        self.stopped.borrow().is_some()
    }

    /// Where the budget ran out, if it did.
    pub fn stopped(&self) -> Option<Stopped> {
        self.stopped.borrow().clone()
    }

    /// Nodes counted so far.
    pub fn nodes_seen(&self) -> usize {
        self.nodes.get()
    }
}

thread_local! {
    static CURRENT: RefCell<Vec<Rc<Budget>>> = const { RefCell::new(Vec::new()) };
}

/// Run `body` with `budget` installed as this thread's current budget; the
/// previous one (if any) comes back afterwards, even on a panic.
pub fn with_budget<R>(budget: &Rc<Budget>, body: impl FnOnce() -> R) -> R {
    struct Pop;
    impl Drop for Pop {
        fn drop(&mut self) {
            CURRENT.with(|stack| {
                stack.borrow_mut().pop();
            });
        }
    }
    CURRENT.with(|stack| stack.borrow_mut().push(Rc::clone(budget)));
    let _pop = Pop;
    body()
}

/// The budget installed on this thread, if any.
pub fn current() -> Option<Rc<Budget>> {
    CURRENT.with(|stack| stack.borrow().last().cloned())
}

/// [`Budget::tick`] on the current budget; `true` when there is none.
pub fn tick(nodes: usize) -> bool {
    current().is_none_or(|budget| budget.tick(nodes))
}

/// [`Budget::check`] on the current budget; `true` when there is none.
pub fn check() -> bool {
    current().is_none_or(|budget| budget.check())
}

/// [`Budget::set_stage`] on the current budget; nothing when there is none.
pub fn set_stage(stage: impl Into<String>) {
    if let Some(budget) = current() {
        budget.set_stage(stage);
    }
}

/// Name the per-root stage `"{what} root {index + 1}/{total}"` and check the
/// current budget: `false` means stop looping. Always `true` without a budget.
pub fn enter_root(what: &str, index: usize, total: usize) -> bool {
    match current() {
        Some(budget) => {
            budget.set_stage(format!("{what} root {}/{total}", index + 1));
            budget.check()
        }
        None => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_clock() -> (Rc<Cell<Duration>>, impl Fn() -> Duration) {
        let now = Rc::new(Cell::new(Duration::ZERO));
        let reader = Rc::clone(&now);
        (now, move || reader.get())
    }

    /// Invariant: the clock is read once per 256 counted nodes, not per node,
    /// and an expired budget stays expired.
    #[test]
    fn tick_reads_the_clock_every_256_nodes_and_stays_stopped() {
        let (now, clock) = fake_clock();
        let budget = Budget::with_clock(Duration::from_secs(8), clock);
        now.set(Duration::from_secs(9));
        for _ in 0..(CHECK_EVERY_NODES - 1) {
            assert!(budget.tick(1), "no clock read yet");
        }
        assert!(!budget.tick(1), "the 256th node reads the clock");
        now.set(Duration::ZERO);
        assert!(!budget.tick(1), "sticky once stopped");
        assert!(!budget.check());
        assert_eq!(budget.nodes_seen(), CHECK_EVERY_NODES);
    }

    /// Invariant: a stop names the stage that was running and when it noticed.
    #[test]
    fn a_stop_records_the_stage_and_elapsed_time() {
        let (now, clock) = fake_clock();
        let budget = Budget::with_clock(Duration::from_secs(20), clock);
        budget.set_stage("cleanup 3/680");
        assert!(budget.check());
        now.set(Duration::from_secs(21));
        budget.set_stage("contrast");
        assert!(!budget.check());
        let stopped = budget.stopped().expect("stopped");
        assert_eq!(stopped.stage, "contrast");
        assert_eq!(stopped.elapsed, Duration::from_secs(21));
    }

    /// Invariant: without an installed budget nothing is limited, and the
    /// installed budget is restored after nested scopes.
    #[test]
    fn ambient_budget_is_scoped() {
        assert!(tick(1_000_000) && check());
        let outer = Rc::new(Budget::new(Duration::from_secs(60)));
        with_budget(&outer, || {
            let (now, clock) = fake_clock();
            let inner = Rc::new(Budget::with_clock(Duration::from_secs(1), clock));
            now.set(Duration::from_secs(2));
            with_budget(&inner, || assert!(!check()));
            assert!(check(), "the outer budget is current again");
        });
        assert!(current().is_none());
    }
}
