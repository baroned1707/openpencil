//! Review-session lifecycle of the Preview transport bar: strip projection,
//! commands, the per-frame tick and the review rebuild policy.

use super::{
    PreviewTransportController, TransportCommand, TransportEnv, TransportOutcome, FRAME_MS,
    MAX_TICK_MS,
};
use op_editor_core::editor_ui_state::PreviewTransportMode;
use op_editor_core::preview_timeline_projection::project;
use op_editor_core::walkers::find_node;
use op_editor_core::{EditorState, NodeId};
use op_preview_core::{PreviewEnterError, PreviewSession};

impl PreviewTransportController {
    /// Re-project the strips when the document changed, and fit the ruler to them.
    /// A changed document invalidates the review session built from the old one.
    pub fn sync_strips(&mut self, editor: &mut EditorState) {
        let generation = editor.document_generation();
        if self.strips_generation == Some(generation) {
            return;
        }
        let roots = editor.active_children();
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
        let had_strips = self.strips_generation.is_some();
        self.strips = strips;
        self.strip_names = names;
        self.strips_generation = Some(generation);
        if had_strips {
            self.back_to_live_state(editor);
        }
        Self::state_mut(editor).set_ruler_ms(ruler_ms);
    }

    /// Apply a command from the bar. Only state changes here; the review
    /// session catches up in [`Self::sync_review`].
    pub fn apply(&mut self, env: TransportEnv<'_>, command: TransportCommand) -> TransportOutcome {
        let TransportEnv {
            editor,
            live,
            now_ms,
            slideshow_active,
        } = env;
        let mut outcome = TransportOutcome::default();
        let Some(live) = live else {
            return outcome;
        };
        if slideshow_active {
            return outcome;
        }
        self.sync_strips(editor);
        if Self::state(editor).ruler_ms == 0 {
            return outcome;
        }
        self.build_failed = false;
        self.last_tick_ms = Some(now_ms);
        let was_live = !Self::in_review(editor);
        match command {
            TransportCommand::Live => {
                self.back_to_live_state(editor);
                restart_live_session(live, editor, &mut outcome);
                return outcome;
            }
            TransportCommand::Restart if was_live => {
                restart_live_session(live, editor, &mut outcome);
                return outcome;
            }
            _ => {}
        }
        if was_live {
            // Live's clock becomes the playhead before any transition reads it.
            let elapsed_ms = live.lifecycle_elapsed_ms();
            let state = Self::state_mut(editor);
            state.playhead_ms = elapsed_ms.min(state.ruler_ms);
        }
        let state = Self::state_mut(editor);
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
        outcome.dirty = true;
        outcome
    }

    /// State half of leaving Review: the bar is Live again and no review session exists.
    fn back_to_live_state(&mut self, editor: &mut EditorState) {
        Self::state_mut(editor).to_live();
        self.review = None;
        self.shown_ms = 0;
    }

    /// Per-frame work before Preview paints: project the strips of a changed
    /// document and bring the review session to the playhead.
    pub fn frame_begin(&mut self, env: TransportEnv<'_>) -> TransportOutcome {
        if env.live.is_none() {
            return TransportOutcome::default();
        }
        self.sync_strips(env.editor);
        self.sync_review(env)
    }

    /// Per-frame step of the bar: advance the playhead by the real time that
    /// passed, then bring the review session to it. `changed` says whether
    /// the frame needs a repaint.
    pub fn tick(&mut self, env: TransportEnv<'_>) -> TransportOutcome {
        if env.live.is_none() {
            self.last_tick_ms = None;
            return TransportOutcome::default();
        }
        self.sync_strips(env.editor);
        let last_ms = self.last_tick_ms.replace(env.now_ms);
        let dt_ms = last_ms.map_or(0, |last| env.now_ms.saturating_sub(last).min(MAX_TICK_MS));
        let state = Self::state_mut(env.editor);
        let was_playing = state.mode == PreviewTransportMode::Review && state.playing;
        state.tick(dt_ms);
        let mut outcome = self.sync_review(env);
        outcome.changed |= was_playing;
        outcome
    }

    /// Bring the review session to the playhead. `changed` says whether the
    /// shown frame changed. Forward movement advances the session, backward
    /// movement rebuilds it; a build failure returns to Live and raises the
    /// bar's notice.
    pub fn sync_review(&mut self, env: TransportEnv<'_>) -> TransportOutcome {
        self.sync_review_with(env, |live, at_ms| live.review_at(at_ms))
    }

    /// [`Self::sync_review`] with the review build injected (for failure tests).
    pub fn sync_review_with(
        &mut self,
        env: TransportEnv<'_>,
        build: impl FnOnce(&PreviewSession, u64) -> Result<PreviewSession, PreviewEnterError>,
    ) -> TransportOutcome {
        let mut outcome = TransportOutcome::default();
        if !Self::in_review(env.editor) || env.live.is_none() {
            outcome.changed = self.review.take().is_some();
            return outcome;
        }
        let target_ms = Self::state(env.editor).playhead_ms;
        if let Some(review) = self.review.as_mut() {
            if target_ms > self.shown_ms {
                review.review_advance_to(target_ms);
                self.shown_ms = target_ms;
                outcome.changed = true;
                return outcome;
            }
            if target_ms == self.shown_ms {
                return outcome;
            }
        }
        let Some(live) = env.live.as_deref() else {
            return outcome;
        };
        match build(live, target_ms) {
            Ok(review) => {
                self.review = Some(review);
                self.shown_ms = target_ms;
                self.builds += 1;
            }
            Err(_) => {
                self.back_to_live_state(env.editor);
                self.build_failed = true;
            }
        }
        outcome.changed = true;
        outcome.dirty = true;
        outcome
    }

    /// The next time the host should wake for the bar: soon while Review is
    /// playing or has not caught up with the playhead; `None` when it is at rest.
    pub fn wake_deadline_ms(
        &self,
        editor: &EditorState,
        live_present: bool,
        now_ms: u64,
    ) -> Option<u64> {
        let state = Self::state(editor);
        if !live_present || state.mode != PreviewTransportMode::Review {
            return None;
        }
        let caught_up = self.review.is_some() && self.shown_ms == state.playhead_ms;
        (state.playing || !caught_up).then(|| now_ms.saturating_add(FRAME_MS))
    }
}

/// Start the Live session over, as a fresh entry (clock and runtime state).
fn restart_live_session(
    live: &mut PreviewSession,
    editor: &mut EditorState,
    outcome: &mut TransportOutcome,
) {
    if let Err(error) = live.reset() {
        editor.editor_ui.preview.warnings = vec![format!("preview: {error}")];
    }
    outcome.live_restarted = true;
    outcome.dirty = true;
}
