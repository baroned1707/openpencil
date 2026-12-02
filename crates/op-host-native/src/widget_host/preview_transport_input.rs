//! Pointer, wheel and key input of the Preview transport bar.
//!
//! The bar floats over the Preview, so a press inside its pill is the bar's
//! and never reaches the Preview content. Buttons act on release when the
//! pointer is still over the one that was pressed (the device switcher's
//! rule); the ruler seeks on press and keeps following the pointer, anywhere
//! on screen, until release. While the bar is in Review the Live session gets
//! no pointer, wheel or text input at all.

use crate::widget_host::preview_transport_host::TransportCommand;
use crate::widget_host::WidgetHostNative;
use jian_core::gesture::{KeyValue, NamedKey};
use op_editor_ui::widgets::preview_transport_bar::{
    key_to_action, max_scroll_rows, TransportHit, TransportKeyAction,
};
use op_editor_ui::{Point2D, Rect};

/// Whether `point` lies inside `rect`.
fn contains(rect: Rect, point: Point2D) -> bool {
    point.x >= rect.origin.x
        && point.x < rect.origin.x + rect.size.x
        && point.y >= rect.origin.y
        && point.y < rect.origin.y + rect.size.y
}

/// A hover value that does not change while the pointer slides along the ruler.
fn hover_key(hit: TransportHit) -> TransportHit {
    match hit {
        TransportHit::RulerAt(_) => TransportHit::RulerAt(0),
        other => other,
    }
}

/// The key a host reports by name (`preview_dispatch_key`'s spelling) as a `KeyValue`.
fn key_value(name: &str) -> Option<KeyValue> {
    Some(match name {
        " " | "Space" => KeyValue::Named(NamedKey::Space),
        "ArrowLeft" => KeyValue::Named(NamedKey::ArrowLeft),
        "ArrowRight" => KeyValue::Named(NamedKey::ArrowRight),
        "PageUp" => KeyValue::Named(NamedKey::PageUp),
        "PageDown" => KeyValue::Named(NamedKey::PageDown),
        "Home" => KeyValue::Named(NamedKey::Home),
        "End" => KeyValue::Named(NamedKey::End),
        _ => return None,
    })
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
    ) -> Option<(bool, TransportHit)> {
        let canvas = self.preview_canvas_rect(viewport_w, viewport_h);
        let point = Point2D::new(x, y);
        self.with_transport_view(|view| {
            let in_pill = view
                .layout(canvas)
                .is_some_and(|layout| contains(layout.pill, point));
            (in_pill, view.hit_test(canvas, point))
        })
    }

    /// Whether the bar owns the keyboard: it was pressed last and is on screen.
    pub fn preview_transport_has_focus(&self) -> bool {
        self.preview_transport.bar_focused && self.transport_visible()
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
        let Some((true, hit)) = target else {
            self.preview_transport.bar_focused = false;
            return false;
        };
        self.preview_transport.bar_focused = true;
        self.preview_transport.hover = Some(hover_key(hit));
        if let TransportHit::RulerAt(ms) = hit {
            self.editor_state.editor_ui.preview_transport.begin_drag();
            self.transport_apply(TransportCommand::SeekTo(ms));
        }
        self.preview_transport.pressed = Some(hover_key(hit));
        self.mark_dirty();
        true
    }

    /// A release: ends a ruler drag, or activates the button that was pressed
    /// when the pointer is still over it. Returns whether the bar took it.
    pub(in crate::widget_host) fn transport_release(&mut self) -> bool {
        let pressed = self.preview_transport.pressed.take();
        let was_dragging = self.editor_state.editor_ui.preview_transport.dragging;
        if was_dragging {
            self.editor_state.editor_ui.preview_transport.end_drag();
        }
        let Some(pressed) = pressed else {
            return was_dragging;
        };
        if !was_dragging && self.preview_transport.hover == Some(pressed) {
            match pressed {
                TransportHit::PlayPause => self.transport_apply(TransportCommand::PlayPause),
                TransportHit::Restart => self.transport_apply(TransportCommand::Restart),
                TransportHit::Live => self.transport_apply(TransportCommand::Live),
                TransportHit::Speed(speed) => self.transport_apply(TransportCommand::Speed(speed)),
                TransportHit::RulerAt(_) | TransportHit::Chip | TransportHit::None => {}
            }
        }
        self.mark_dirty();
        true
    }

    /// A ruler drag follows the pointer wherever it is. Returns `Some` while a
    /// drag runs (the move is consumed), `None` otherwise. It runs from the
    /// Preview hover tier, which every move reaches while Preview is on.
    pub(in crate::widget_host) fn transport_drag_move(&mut self, x: f32) -> Option<bool> {
        if !self.editor_state.editor_ui.preview_transport.dragging {
            return None;
        }
        let canvas = self.preview_canvas_rect(self.last_viewport_w, self.last_viewport_h);
        if let Some(Some(ms)) = self.with_transport_view(|view| view.ruler_ms_at(canvas, x)) {
            self.transport_apply(TransportCommand::SeekTo(ms));
        }
        Some(true)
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
        let hover = match target {
            Some((true, hit)) => Some(hover_key(hit)),
            _ => None,
        };
        if self.preview_transport.hover != hover {
            self.preview_transport.hover = hover;
            self.mark_dirty();
        }
        hover.is_some()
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
        let Some((true, _)) = self.transport_target_at(x, y, viewport_w, viewport_h) else {
            return false;
        };
        let last_row = max_scroll_rows(self.preview_transport.strips.len());
        let host = &mut self.preview_transport;
        let rows = if delta_y > 0.0 {
            host.scroll_rows.saturating_add(1)
        } else if delta_y < 0.0 {
            host.scroll_rows.saturating_sub(1)
        } else {
            host.scroll_rows
        }
        .min(last_row);
        if rows != host.scroll_rows {
            host.scroll_rows = rows;
            self.mark_dirty();
        }
        true
    }

    /// A key, by `preview_dispatch_key`'s name for it. Acts only while the bar
    /// has focus (so it never takes a key from Preview content); Escape is not
    /// a bar key and keeps exiting Preview. Returns whether the bar used it.
    pub fn preview_transport_key(&mut self, key: &str, shift: bool) -> bool {
        if !self.preview_transport_has_focus() {
            return false;
        }
        let Some(action) = key_value(key).and_then(|value| key_to_action(&value, shift)) else {
            return false;
        };
        self.transport_apply(match action {
            TransportKeyAction::TogglePlay => TransportCommand::PlayPause,
            TransportKeyAction::StepBy(delta_ms) => TransportCommand::StepBy(delta_ms),
            TransportKeyAction::JumpToStart => TransportCommand::JumpToStart,
            TransportKeyAction::JumpToEnd => TransportCommand::JumpToEnd,
        });
        true
    }
}
