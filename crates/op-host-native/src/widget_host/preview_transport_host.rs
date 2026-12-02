//! Host side of the Preview transport bar: the review session and its clock.
//!
//! The bar's state machine (`PreviewTransportState`) owns the playhead, the
//! play / pause state and the speed; this module owns the second
//! `PreviewSession` ("review session") that shows the frame at the playhead
//! and keeps it in step with that state. Rules it enforces:
//!
//! * The Live session is never driven by Review: Review reads Live's
//!   lifecycle clock once (when the person leaves Live) and never writes to it.
//!   Only a return to Live touches Live, by restarting it from 0.
//! * The review session is never given the host clock (`set_now_ms`,
//!   `reconcile`, `pump`): its time moves only through `review_advance_to`
//!   and `review_at`, so its paused clock cannot drift.
//! * Commands only change state. The session is brought up to date by
//!   [`WidgetHostNative::transport_sync_review`], once per frame, so a drag
//!   rebuilds the session at most once per frame and the latest position wins.
//!   Going forward advances the existing session; going backward rebuilds it.
//! * A failed build returns to Live and raises `build_failed` for the bar.

use super::WidgetHostNative;
use crate::preview::{PreviewEnterError, PreviewSession};
use op_editor_core::editor_ui_state::{PlaybackSpeed, PreviewTransportMode, PreviewTransportState};
use op_editor_core::motion_timeline_projection::{project, TimelineStrip};
use op_editor_core::walkers::find_node;
use op_editor_core::NodeId;
use op_editor_ui::widgets::preview_transport_bar::TransportHit;

/// Longest real time one frame may add to the playhead. A stalled event loop
/// must not make Review jump forward when it wakes up.
const MAX_TICK_MS: u64 = 250;
/// Wake interval while Review is moving, in milliseconds (about 60 fps).
const FRAME_MS: u64 = 16;

/// What the person asked the bar to do (pointer and keys both end up here).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::widget_host) enum TransportCommand {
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

/// Review session, projected strips and clocks of the transport bar.
#[derive(Default)]
pub(in crate::widget_host) struct PreviewTransportHost {
    /// The paused session painted while the bar is in Review.
    pub(in crate::widget_host) review: Option<PreviewSession>,
    /// Time, in milliseconds, the review session currently shows.
    shown_ms: u64,
    /// The last review build failed: the bar shows its notice in Live.
    pub(in crate::widget_host) build_failed: bool,
    /// Every strip under the active page's roots, in document order.
    pub(in crate::widget_host) strips: Vec<TimelineStrip>,
    /// Node name of each strip (or its id), index for index.
    pub(in crate::widget_host) strip_names: Vec<String>,
    /// Document generation the strips were projected from.
    strips_generation: Option<u64>,
    /// Host clock at the previous tick, for the frame's `dt`.
    last_tick_ms: Option<u64>,
    /// Region under the pointer (`None` outside the bar).
    pub(in crate::widget_host) hover: Option<TransportHit>,
    /// Region held down by the pointer.
    pub(in crate::widget_host) pressed: Option<TransportHit>,
    /// The bar was pressed last, so keys go to it (never to Preview content).
    pub(in crate::widget_host) bar_focused: bool,
    /// Index of the first visible node row of the strips.
    pub(in crate::widget_host) scroll_rows: usize,
    /// How many times a review session was built (rebuilds are the cost to watch).
    #[cfg(test)]
    pub(in crate::widget_host) builds: u32,
}

impl WidgetHostNative {
    fn transport_state(&self) -> &PreviewTransportState {
        &self.editor_state.editor_ui.preview_transport
    }

    fn transport_state_mut(&mut self) -> &mut PreviewTransportState {
        &mut self.editor_state.editor_ui.preview_transport
    }

    /// Whether the bar is in Review (Live content must then get no pointer input).
    pub(in crate::widget_host) fn transport_in_review(&self) -> bool {
        self.transport_state().mode == PreviewTransportMode::Review
    }

    /// Whether the bar is on screen: a Preview with animations, not a slideshow.
    pub(in crate::widget_host) fn transport_visible(&self) -> bool {
        self.preview.is_some()
            && !self.preview_slideshow_active()
            && self.transport_state().ruler_ms > 0
    }

    /// The session to paint: the review session while the bar is in Review and
    /// it is built, otherwise the Live one.
    pub(in crate::widget_host) fn preview_paint_session(&self) -> Option<&PreviewSession> {
        if self.transport_in_review() {
            if let Some(review) = self.preview_transport.review.as_ref() {
                return Some(review);
            }
        }
        self.preview.as_ref()
    }

    /// Forget everything about the bar (Preview entered, exited or replaced).
    pub(in crate::widget_host) fn transport_clear(&mut self) {
        self.preview_transport = PreviewTransportHost::default();
        *self.transport_state_mut() = PreviewTransportState::default();
    }

    /// Re-project the strips when the document changed, and fit the ruler to them.
    /// A changed document invalidates the review session built from the old one.
    pub(in crate::widget_host) fn transport_sync_strips(&mut self) {
        let generation = self.editor_state.document_generation();
        if self.preview_transport.strips_generation == Some(generation) {
            return;
        }
        let roots = self.editor_state.active_children();
        let mut strips = Vec::new();
        for root in roots {
            strips.extend(project(root).strips);
        }
        let names = strips
            .iter()
            .map(|strip| {
                find_node(roots, &NodeId::new(strip.node_id.as_str()))
                    .and_then(|node| {
                        op_editor_core::pen_node_ext::PenNodeExt::base(node)
                            .name
                            .clone()
                    })
                    .unwrap_or_else(|| strip.node_id.clone())
            })
            .collect();
        let ruler_ms = strips.iter().map(|strip| strip.end_ms).max().unwrap_or(0);
        let had_strips = self.preview_transport.strips_generation.is_some();
        self.preview_transport.strips = strips;
        self.preview_transport.strip_names = names;
        self.preview_transport.strips_generation = Some(generation);
        if had_strips {
            self.transport_back_to_live_state();
        }
        self.transport_state_mut().set_ruler_ms(ruler_ms);
    }

    /// Apply a command from the bar. Only state changes here; the review
    /// session catches up in [`Self::transport_sync_review`].
    pub(in crate::widget_host) fn transport_apply(&mut self, command: TransportCommand) {
        if self.preview.is_none() || self.preview_slideshow_active() {
            return;
        }
        self.transport_sync_strips();
        if self.transport_state().ruler_ms == 0 {
            return;
        }
        self.preview_transport.build_failed = false;
        self.preview_transport.last_tick_ms = Some(self.now_ms);
        let was_live = !self.transport_in_review();
        match command {
            TransportCommand::Live => {
                self.transport_return_to_live();
                return;
            }
            TransportCommand::Restart if was_live => {
                self.restart_live_session();
                return;
            }
            _ => {}
        }
        if was_live {
            // Live's clock becomes the playhead before any transition reads it.
            let elapsed_ms = self
                .preview
                .as_ref()
                .map_or(0, PreviewSession::lifecycle_elapsed_ms);
            let state = self.transport_state_mut();
            state.playhead_ms = elapsed_ms.min(state.ruler_ms);
        }
        let state = self.transport_state_mut();
        match command {
            TransportCommand::PlayPause => state.toggle_play(),
            TransportCommand::Restart => state.restart(),
            TransportCommand::Speed(speed) => state.set_speed(speed),
            TransportCommand::SeekTo(ms) => state.seek(ms),
            TransportCommand::StepBy(delta_ms) => state.step_by(delta_ms),
            TransportCommand::JumpToStart => state.jump_to_start(),
            TransportCommand::JumpToEnd => state.jump_to_end(),
            TransportCommand::Live => {}
        }
        self.mark_dirty();
    }

    /// Leave Review: drop the review session and start Live over from 0.
    fn transport_return_to_live(&mut self) {
        self.transport_back_to_live_state();
        self.restart_live_session();
    }

    /// State half of leaving Review: the bar is Live again and no review session exists.
    fn transport_back_to_live_state(&mut self) {
        self.transport_state_mut().to_live();
        self.preview_transport.review = None;
        self.preview_transport.shown_ms = 0;
    }

    /// Start the Live session over, as a fresh entry (clock and runtime state).
    fn restart_live_session(&mut self) {
        if let Some(live) = self.preview.as_mut() {
            if let Err(error) = live.reset() {
                self.editor_state.editor_ui.preview.warnings = vec![format!("preview: {error}")];
            }
        }
        self.preview_pressed_pids.clear();
        self.preview_last_doc_by_pid.clear();
        self.mark_dirty();
    }

    /// Per-frame step of the bar: advance the playhead by the real time that
    /// passed, then bring the review session to it. Returns whether the frame
    /// needs a repaint.
    pub(in crate::widget_host) fn transport_tick(&mut self) -> bool {
        if self.preview.is_none() {
            self.preview_transport.last_tick_ms = None;
            return false;
        }
        self.transport_sync_strips();
        let last_ms = self.preview_transport.last_tick_ms.replace(self.now_ms);
        let dt_ms = last_ms.map_or(0, |last| self.now_ms.saturating_sub(last).min(MAX_TICK_MS));
        let state = self.transport_state_mut();
        let was_playing = state.mode == PreviewTransportMode::Review && state.playing;
        state.tick(dt_ms);
        self.transport_sync_review() || was_playing
    }

    /// Bring the review session to the playhead. Returns whether the shown
    /// frame changed. Forward movement advances the session, backward movement
    /// rebuilds it; a build failure returns to Live and raises the bar's notice.
    pub(in crate::widget_host) fn transport_sync_review(&mut self) -> bool {
        self.transport_sync_review_with(|live, at_ms| live.review_at(at_ms))
    }

    pub(in crate::widget_host) fn transport_sync_review_with(
        &mut self,
        build: impl FnOnce(&PreviewSession, u64) -> Result<PreviewSession, PreviewEnterError>,
    ) -> bool {
        if !self.transport_in_review() || self.preview.is_none() {
            return self.preview_transport.review.take().is_some();
        }
        let target_ms = self.transport_state().playhead_ms;
        let host = &mut self.preview_transport;
        if let Some(review) = host.review.as_mut() {
            if target_ms > host.shown_ms {
                review.review_advance_to(target_ms);
                host.shown_ms = target_ms;
                return true;
            }
            if target_ms == host.shown_ms {
                return false;
            }
        }
        let Some(live) = self.preview.as_ref() else {
            return false;
        };
        match build(live, target_ms) {
            Ok(review) => {
                host.review = Some(review);
                host.shown_ms = target_ms;
                #[cfg(test)]
                {
                    host.builds += 1;
                }
            }
            Err(_) => {
                self.transport_back_to_live_state();
                self.preview_transport.build_failed = true;
            }
        }
        self.mark_dirty();
        true
    }

    /// The next time the host should wake for the bar: soon while Review is
    /// playing or has not caught up with the playhead; `None` when it is at rest.
    pub(in crate::widget_host) fn transport_wake_deadline_ms(&self) -> Option<u64> {
        let state = self.transport_state();
        if self.preview.is_none() || state.mode != PreviewTransportMode::Review {
            return None;
        }
        let caught_up = self.preview_transport.review.is_some()
            && self.preview_transport.shown_ms == state.playhead_ms;
        (state.playing || !caught_up).then(|| self.now_ms.saturating_add(FRAME_MS))
    }
}

#[path = "preview_transport_input.rs"]
mod input;
#[path = "preview_transport_view.rs"]
mod view;

#[cfg(all(test, not(target_os = "windows")))]
#[path = "preview_transport_host_tests.rs"]
mod tests;

#[cfg(all(test, not(target_os = "windows")))]
#[path = "preview_transport_paint_tests.rs"]
mod paint_tests;

#[cfg(all(test, not(target_os = "windows")))]
#[path = "preview_transport_input_tests.rs"]
mod input_tests;
