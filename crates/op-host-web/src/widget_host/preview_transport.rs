//! Web glue of the Preview transport bar.
//!
//! The review-session lifecycle, the clock and the press / release / drag /
//! key rules live in `op_editor_host_core::preview_transport`, shared with the
//! native host. This module lends that controller the web host's editor state,
//! Live session and clock, asks the bar's view what lies under the pointer
//! (geometry is the host's), paints the bar, and turns the controller's
//! outcome flags into web effects: a repaint request and dropping the Live
//! runtime's pointer bookkeeping.
//!
//! The web host pumps Live inside its paint pass, so the per-frame tick runs
//! there too, right after Live was pumped (see `paint.rs`).

use super::WidgetHost;
use jian_ops_schema::motion::MotionPreference;
use op_editor_host_core::preview_transport::{
    bar_stage, BarContext, BarPoint, PreviewTransportController, TransportEnv, TransportOutcome,
};
use op_editor_ui::widgets::preview_transport_bar::PreviewTransportView;
use op_editor_ui::widgets::PaintCx;
use op_editor_ui::{Point2D, Rect};
use op_preview_core::PreviewSession;

/// Whether `point` lies inside `rect`.
fn contains(rect: Rect, point: Point2D) -> bool {
    point.x >= rect.origin.x
        && point.x < rect.origin.x + rect.size.x
        && point.y >= rect.origin.y
        && point.y < rect.origin.y + rect.size.y
}

impl WidgetHost {
    /// Run `use_controller` with the controller and what it borrows from the host.
    fn with_transport<R>(
        &mut self,
        use_controller: impl FnOnce(&mut PreviewTransportController, TransportEnv<'_>) -> R,
    ) -> R {
        let slideshow_active = self.preview_slideshow_active();
        let env = TransportEnv {
            editor: &mut self.editor_state,
            live: self.preview.as_mut(),
            now_ms: self.now_ms,
            slideshow_active,
        };
        use_controller(&mut self.preview_transport, env)
    }

    /// Web effects of a controller outcome.
    fn transport_finish(&mut self, outcome: TransportOutcome) -> TransportOutcome {
        if outcome.live_restarted {
            self.preview_pressed_pids.clear();
            self.preview_last_doc_by_pid.clear();
        }
        if outcome.dirty {
            self.mark_dirty();
        }
        outcome
    }

    /// Whether the bar is in Review (Live content must then get no pointer input).
    pub(in crate::widget_host) fn transport_in_review(&self) -> bool {
        PreviewTransportController::in_review(&self.editor_state)
    }

    /// The session to paint: the review session while the bar is in Review and
    /// it is built, otherwise the Live one.
    pub(in crate::widget_host) fn preview_paint_session(&self) -> Option<&PreviewSession> {
        self.preview_transport
            .paint_session(&self.editor_state, self.preview.as_ref())
    }

    /// Forget everything about the bar (Preview entered, exited or replaced).
    pub(in crate::widget_host) fn transport_clear(&mut self) {
        self.preview_transport.clear(&mut self.editor_state);
    }

    /// Per-frame step of the bar, right after Live was pumped: advance the
    /// playhead by the real time that passed and bring the review session to it.
    pub(in crate::widget_host) fn transport_tick(&mut self) -> bool {
        let outcome = self.with_transport(|controller, env| controller.tick(env));
        self.transport_finish(outcome).changed
    }

    /// The next time the host should wake for the bar, `None` when it is at rest.
    pub(in crate::widget_host) fn transport_wake_deadline_ms(&self) -> Option<u64> {
        self.preview_transport.wake_deadline_ms(
            &self.editor_state,
            self.preview.is_some(),
            self.now_ms,
        )
    }

    /// Run `use_view` with the bar's view, or return `None` when the bar is
    /// not on screen (no Preview, a slideshow, or nothing animated).
    pub(in crate::widget_host) fn with_transport_view<R>(
        &self,
        use_view: impl FnOnce(&PreviewTransportView<'_>) -> R,
    ) -> Option<R> {
        // The chip follows the Live session's own motion rule (host preference
        // or document), so the view path never asks the browser.
        let reduced_motion = self
            .preview
            .as_ref()
            .is_some_and(|live| live.effective_motion_preference() == MotionPreference::Reduced);
        let context = BarContext {
            live_present: self.preview.is_some(),
            slideshow_active: self.preview_slideshow_active(),
            reduced_motion,
        };
        self.preview_transport
            .with_view(&self.editor_state, context, use_view)
    }

    /// The rect the bar is laid out in, shared by its paint and every hit
    /// test: the Preview canvas above the StatusBar.
    pub(in crate::widget_host) fn preview_transport_canvas(
        &self,
        viewport_w: f32,
        viewport_h: f32,
    ) -> Rect {
        bar_stage(
            self.preview_canvas_rect(viewport_w, viewport_h),
            self.status_bar_rect(viewport_w, viewport_h),
        )
    }

    /// Paint the bar over the Preview content.
    pub(in crate::widget_host) fn paint_preview_transport(
        &self,
        backend: &mut dyn op_editor_ui::RenderBackend,
        viewport_w: f32,
        viewport_h: f32,
    ) {
        let canvas = self.preview_transport_canvas(viewport_w, viewport_h);
        let mut cx = PaintCx { backend };
        self.with_transport_view(|view| view.paint(&mut cx, canvas, &self.theme));
    }

    /// Where `(x, y)` lies on the bar: its pill and the region under the point.
    /// `None` when the bar is not on screen.
    fn transport_target_at(
        &self,
        x: f32,
        y: f32,
        viewport_w: f32,
        viewport_h: f32,
    ) -> Option<BarPoint> {
        let canvas = self.preview_transport_canvas(viewport_w, viewport_h);
        let point = Point2D::new(x, y);
        self.with_transport_view(|view| BarPoint {
            in_pill: view
                .layout(canvas)
                .is_some_and(|layout| contains(layout.pill, point)),
            hit: view.hit_test(canvas, point),
        })
    }

    /// Whether the bar owns the keyboard: it was pressed last and is on screen.
    pub fn preview_transport_has_focus(&self) -> bool {
        self.preview_transport.has_focus(
            &self.editor_state,
            self.preview.is_some(),
            self.preview_slideshow_active(),
        )
    }

    /// A press. Returns whether the bar took it; a press elsewhere takes the
    /// keyboard focus away from the bar.
    pub(in crate::widget_host) fn transport_press(
        &mut self,
        x: f32,
        y: f32,
        viewport_w: f32,
        viewport_h: f32,
    ) -> bool {
        let target = self.transport_target_at(x, y, viewport_w, viewport_h);
        let outcome = self.with_transport(|controller, env| controller.press(env, target));
        self.transport_finish(outcome).consumed
    }

    /// A release: ends a ruler drag, or activates the button that was pressed
    /// when the pointer is still over it. Returns whether the bar took it.
    pub(in crate::widget_host) fn transport_release(&mut self) -> bool {
        let outcome = self.with_transport(|controller, env| controller.release(env));
        self.transport_finish(outcome).consumed
    }

    /// A ruler drag follows the pointer wherever it is. Returns `Some` while a
    /// drag runs (the move is consumed), `None` otherwise.
    fn transport_drag_move(&mut self, x: f32) -> Option<bool> {
        if !PreviewTransportController::is_dragging(&self.editor_state) {
            return None;
        }
        let canvas = self.preview_transport_canvas(self.last_viewport_w, self.last_viewport_h);
        let ruler_ms = self
            .with_transport_view(|view| view.ruler_ms_at(canvas, x))
            .flatten();
        let outcome = self.with_transport(|controller, env| controller.drag_move(env, ruler_ms));
        Some(self.transport_finish(outcome).consumed)
    }

    /// Hover tracking. Returns whether the move is the bar's (a ruler drag
    /// runs, or the pointer is over the bar), so the Preview content under it
    /// does not see the move.
    pub(in crate::widget_host) fn transport_hover(
        &mut self,
        x: f32,
        y: f32,
        viewport_w: f32,
        viewport_h: f32,
    ) -> bool {
        if let Some(consumed) = self.transport_drag_move(x) {
            return consumed;
        }
        let target = self.transport_target_at(x, y, viewport_w, viewport_h);
        let outcome = self.preview_transport.hover(self.preview.as_mut(), target);
        self.transport_finish(outcome).consumed
    }

    /// The wheel over the bar scrolls its node rows. Returns whether the bar took it.
    pub(in crate::widget_host) fn transport_scroll(
        &mut self,
        x: f32,
        y: f32,
        delta_y: f32,
        viewport_w: f32,
        viewport_h: f32,
    ) -> bool {
        let over_pill = self
            .transport_target_at(x, y, viewport_w, viewport_h)
            .is_some_and(|target| target.in_pill);
        let outcome = self.preview_transport.scroll(over_pill, delta_y);
        self.transport_finish(outcome).consumed
    }

    /// A key, by `preview_dispatch_key`'s name for it. Acts only while the bar
    /// has focus (so it never takes a key from Preview content); Escape is not
    /// a bar key and keeps exiting Preview. Returns whether the bar used it.
    pub(in crate::widget_host) fn preview_transport_key(&mut self, key: &str, shift: bool) -> bool {
        let outcome = self.with_transport(|controller, env| controller.key(env, key, shift));
        self.transport_finish(outcome).consumed
    }
}
