//! Native input glue of the Preview transport bar.
//!
//! Geometry is the host's: this asks the bar's view what lies under the
//! pointer and hands the answer to the shared controller, which owns the
//! press / release / drag / key rules (see `op_editor_host_core::preview_transport`).
//! While the bar is in Review the Live session gets no pointer, wheel or text
//! input at all.

use crate::widget_host::WidgetHostNative;
use op_editor_host_core::preview_transport::{BarPoint, PreviewTransportController};
use op_editor_ui::{Point2D, Rect};

/// Whether `point` lies inside `rect`.
fn contains(rect: Rect, point: Point2D) -> bool {
    point.x >= rect.origin.x
        && point.x < rect.origin.x + rect.size.x
        && point.y >= rect.origin.y
        && point.y < rect.origin.y + rect.size.y
}

impl WidgetHostNative {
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
    /// drag runs (the move is consumed), `None` otherwise. It runs from the
    /// Preview hover tier, which every move reaches while Preview is on.
    pub(in crate::widget_host) fn transport_drag_move(&mut self, x: f32) -> Option<bool> {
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
    pub fn preview_transport_key(&mut self, key: &str, shift: bool) -> bool {
        let outcome = self.with_transport(|controller, env| controller.key(env, key, shift));
        self.transport_finish(outcome).consumed
    }
}
