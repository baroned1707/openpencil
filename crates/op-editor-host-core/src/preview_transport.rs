//! Host-independent controller of the Preview transport bar.
//!
//! The bar's state machine (`PreviewTransportState`, in `EditorUiState`) owns
//! the playhead, the play / pause state and the speed. This controller owns
//! the rest that every host needs and no host should write twice: the second
//! `PreviewSession` ("review session") that shows the frame at the playhead,
//! the projected strips, the pointer and key routing, and the per-frame clock.
//! It has no windowing, GL or wasm-only dependency: a host hands it the editor
//! state, the Live session, the host clock and what the bar's view reports
//! under the pointer, and it hands back what the host must do next.
//!
//! Rules it enforces:
//!
//! * The Live session is never driven by Review: Review reads Live's lifecycle
//!   clock once (when the person leaves Live) and never writes to it. Only a
//!   return to Live touches Live, by restarting it from 0.
//! * The review session is never given the host clock (`set_now_ms`,
//!   `reconcile`, `pump`): its time moves only through `review_advance_to`
//!   and `review_at`, so its paused clock cannot drift.
//! * Commands only change state. The session is brought up to date by
//!   [`PreviewTransportController::sync_review`], once per frame, so a drag
//!   rebuilds the session at most once per frame and the latest position wins.
//!   Going forward advances the existing session; going backward rebuilds it.
//! * A failed build returns to Live and raises `build_failed` for the bar.

use op_editor_core::editor_ui_state::preview_transport_input::TransportHit;
use op_editor_core::editor_ui_state::{PlaybackSpeed, PreviewTransportMode, PreviewTransportState};
use op_editor_core::preview_timeline_projection::TimelineStrip;
use op_editor_core::EditorState;
use op_preview_core::PreviewSession;

mod input;
mod lifecycle;
mod view;

pub use view::{bar_stage, BarContext};

/// Longest real time one frame may add to the playhead. A stalled event loop
/// must not make Review jump forward when it wakes up.
pub const MAX_TICK_MS: u64 = 250;
/// Wake interval while Review is moving, in milliseconds (about 60 fps).
pub const FRAME_MS: u64 = 16;

/// What the person asked the bar to do (pointer and keys both end up here).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransportCommand {
    /// Play when paused, pause when playing.
    PlayPause,
    /// Back to 0 (a fresh Live entry when in Live).
    Restart,
    /// Leave Review: a fresh Live entry.
    Live,
    /// Pick a playback speed preset.
    Speed(PlaybackSpeed),
    /// Move the playhead to this time.
    SeekTo(u64),
    /// Move the playhead by this many milliseconds (negative goes back).
    StepBy(i64),
    /// Jump to the start of the ruler.
    JumpToStart,
    /// Jump to the end of the ruler.
    JumpToEnd,
}

/// Where a point lies on the bar, as the bar's view reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BarPoint {
    /// The point is inside the bar's pill (so the bar owns the event).
    pub in_pill: bool,
    /// The region under the point.
    pub hit: TransportHit,
}

/// What the host must do after a controller call.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct TransportOutcome {
    /// The bar took the input event (the Preview content must not see it).
    pub consumed: bool,
    /// The frame to paint changed: the host should repaint.
    pub changed: bool,
    /// The host should mark its editor state dirty.
    pub dirty: bool,
    /// The Live session was restarted: the host drops its pointer bookkeeping
    /// for it (pressed pointer ids and their last positions).
    pub live_restarted: bool,
}

/// What the host lends the controller for one call.
pub struct TransportEnv<'a> {
    /// The editor state: document, active page and the bar's state machine.
    pub editor: &'a mut EditorState,
    /// The Live session, or `None` when Preview is not running.
    pub live: Option<&'a mut PreviewSession>,
    /// The host clock, in milliseconds.
    pub now_ms: u64,
    /// A deck is presenting; the bar is not shown then.
    pub slideshow_active: bool,
}

/// Review session, projected strips, pointer state and clocks of the bar.
#[derive(Default)]
pub struct PreviewTransportController {
    /// The paused session painted while the bar is in Review.
    review: Option<PreviewSession>,
    /// Time, in milliseconds, the review session currently shows.
    shown_ms: u64,
    /// The last review build failed: the bar shows its notice in Live.
    build_failed: bool,
    /// Every strip under the active page's roots, in document order.
    strips: Vec<TimelineStrip>,
    /// Node name of each strip (or its id), index for index.
    strip_names: Vec<String>,
    /// Document generation the strips were projected from.
    strips_generation: Option<u64>,
    /// Host clock at the previous tick, for the frame's `dt`.
    last_tick_ms: Option<u64>,
    /// Region under the pointer (`None` outside the bar).
    hover: Option<TransportHit>,
    /// Region held down by the pointer.
    pressed: Option<TransportHit>,
    /// The bar was pressed last, so keys go to it (never to Preview content).
    bar_focused: bool,
    /// Index of the first visible node row of the strips.
    scroll_rows: usize,
    /// How many times a review session was built (rebuilds are the cost to watch).
    builds: u32,
}

impl PreviewTransportController {
    /// The bar's state machine inside the editor state.
    fn state(editor: &EditorState) -> &PreviewTransportState {
        &editor.editor_ui.preview_transport
    }

    fn state_mut(editor: &mut EditorState) -> &mut PreviewTransportState {
        &mut editor.editor_ui.preview_transport
    }

    /// Whether the bar is in Review (Live content must then get no pointer input).
    pub fn in_review(editor: &EditorState) -> bool {
        Self::state(editor).mode == PreviewTransportMode::Review
    }

    /// Whether the bar is on screen: a Preview with animations, not a slideshow.
    pub fn visible(editor: &EditorState, live_present: bool, slideshow_active: bool) -> bool {
        live_present && !slideshow_active && Self::state(editor).ruler_ms > 0
    }

    /// Whether the floating chat panel must be neither painted nor hit while a
    /// Live Preview session exists: it would cover the bar and take its presses.
    /// Only the paint and input decision changes; the chat's stored state
    /// (open, size, position) is untouched, so it reappears as it was on exit.
    pub fn hides_floating_chat(live_present: bool) -> bool {
        live_present
    }

    /// The session to paint: the review session while the bar is in Review and
    /// it is built, otherwise the Live one.
    pub fn paint_session<'a>(
        &'a self,
        editor: &EditorState,
        live: Option<&'a PreviewSession>,
    ) -> Option<&'a PreviewSession> {
        if Self::in_review(editor) {
            if let Some(review) = self.review.as_ref() {
                return Some(review);
            }
        }
        live
    }

    /// The review session, when one is built.
    pub fn review(&self) -> Option<&PreviewSession> {
        self.review.as_ref()
    }

    /// The review session, mutably (the host forwards accepted images to it).
    pub fn review_mut(&mut self) -> Option<&mut PreviewSession> {
        self.review.as_mut()
    }

    /// The last review build failed and the bar shows its notice.
    pub fn build_failed(&self) -> bool {
        self.build_failed
    }

    /// Index of the first visible node row of the strips.
    pub fn scroll_rows(&self) -> usize {
        self.scroll_rows
    }

    /// How many review sessions were built so far.
    pub fn builds(&self) -> u32 {
        self.builds
    }

    /// Node names of the projected strips, index for index.
    pub fn strip_names(&self) -> &[String] {
        &self.strip_names
    }

    /// Whether the bar owns the keyboard: it was pressed last and is on screen.
    pub fn has_focus(
        &self,
        editor: &EditorState,
        live_present: bool,
        slideshow_active: bool,
    ) -> bool {
        self.bar_focused && Self::visible(editor, live_present, slideshow_active)
    }

    /// Take the keyboard away from the bar (a press handled elsewhere).
    pub fn blur(&mut self) {
        self.bar_focused = false;
    }

    /// Forget everything about the bar (Preview entered, exited or replaced).
    pub fn clear(&mut self, editor: &mut EditorState) {
        *self = Self::default();
        *Self::state_mut(editor) = PreviewTransportState::default();
    }
}

#[cfg(test)]
mod tests;
