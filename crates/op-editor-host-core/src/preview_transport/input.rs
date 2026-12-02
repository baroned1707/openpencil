//! Pointer, wheel and key routing of the Preview transport bar.
//!
//! The bar floats over the Preview, so a press inside its pill is the bar's
//! and never reaches the Preview content. Buttons act on release when the
//! pointer is still over the one that was pressed (the device switcher's
//! rule); the ruler seeks on press and keeps following the pointer, anywhere
//! on screen, until release. While the bar is in Review the Live session gets
//! no pointer, wheel or text input at all (the host enforces that with
//! [`PreviewTransportController::in_review`]).
//!
//! Geometry stays with the host: it asks the bar's view what lies under the
//! pointer and passes the answer in as a [`BarPoint`].

use super::{
    BarPoint, PreviewTransportController, TransportCommand, TransportEnv, TransportOutcome,
};
use jian_core::gesture::{KeyValue, NamedKey};
use op_editor_core::editor_ui_state::preview_transport_input::{
    key_to_action, max_scroll_rows, TransportHit, TransportKeyAction,
};
use op_editor_core::EditorState;
use op_preview_core::PreviewSession;

/// A hover value that does not change while the pointer slides along the ruler.
fn hover_key(hit: TransportHit) -> TransportHit {
    match hit {
        TransportHit::RulerAt(_) => TransportHit::RulerAt(0),
        other => other,
    }
}

/// The key a host reports by name as a `KeyValue`.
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

impl PreviewTransportController {
    /// Whether a ruler drag runs right now.
    pub fn is_dragging(editor: &EditorState) -> bool {
        Self::state(editor).dragging
    }

    /// A press. `target` is what the bar's view reports under the pointer
    /// (`None` when the bar is not on screen). `consumed` says whether the bar
    /// took it; a press elsewhere takes the keyboard focus away from the bar.
    pub fn press(&mut self, env: TransportEnv<'_>, target: Option<BarPoint>) -> TransportOutcome {
        let Some(BarPoint { in_pill: true, hit }) = target else {
            self.bar_focused = false;
            return TransportOutcome::default();
        };
        self.bar_focused = true;
        self.hover = Some(hover_key(hit));
        let mut outcome = TransportOutcome::default();
        if let TransportHit::RulerAt(ms) = hit {
            Self::state_mut(env.editor).begin_drag();
            outcome = self.apply(env, TransportCommand::SeekTo(ms));
        }
        self.pressed = Some(hover_key(hit));
        outcome.consumed = true;
        outcome.dirty = true;
        outcome
    }

    /// A release: ends a ruler drag, or activates the button that was pressed
    /// when the pointer is still over it. `consumed` says whether the bar took it.
    pub fn release(&mut self, env: TransportEnv<'_>) -> TransportOutcome {
        let pressed = self.pressed.take();
        let was_dragging = Self::state(env.editor).dragging;
        if was_dragging {
            Self::state_mut(env.editor).end_drag();
        }
        let Some(pressed) = pressed else {
            return TransportOutcome {
                consumed: was_dragging,
                ..TransportOutcome::default()
            };
        };
        let mut outcome = TransportOutcome::default();
        if !was_dragging && self.hover == Some(pressed) {
            let command = match pressed {
                TransportHit::PlayPause => Some(TransportCommand::PlayPause),
                TransportHit::Restart => Some(TransportCommand::Restart),
                TransportHit::Live => Some(TransportCommand::Live),
                TransportHit::Speed(speed) => Some(TransportCommand::Speed(speed)),
                TransportHit::RulerAt(_) | TransportHit::Chip | TransportHit::None => None,
            };
            if let Some(command) = command {
                outcome = self.apply(env, command);
            }
        }
        outcome.consumed = true;
        outcome.dirty = true;
        outcome
    }

    /// A ruler drag follows the pointer wherever it is. `ruler_ms` is the time
    /// under the pointer's x (what the bar's view reports, `None` when it has
    /// none). Call it only while [`Self::is_dragging`]; the move is consumed.
    pub fn drag_move(&mut self, env: TransportEnv<'_>, ruler_ms: Option<u64>) -> TransportOutcome {
        let mut outcome = match ruler_ms {
            Some(ms) => self.apply(env, TransportCommand::SeekTo(ms)),
            None => TransportOutcome::default(),
        };
        outcome.consumed = true;
        outcome
    }

    /// Hover tracking outside a drag. `consumed` says whether the pointer is
    /// over the bar, so the Preview content under it must not see the move.
    /// Entering the bar also clears the hover the content already had, which
    /// the content would otherwise keep until the pointer came back to it.
    pub fn hover(
        &mut self,
        live: Option<&mut PreviewSession>,
        target: Option<BarPoint>,
    ) -> TransportOutcome {
        let hover = match target {
            Some(BarPoint { in_pill: true, hit }) => Some(hover_key(hit)),
            _ => None,
        };
        let mut outcome = TransportOutcome::default();
        if self.hover != hover {
            self.hover = hover;
            outcome.dirty = true;
        }
        outcome.consumed = hover.is_some();
        if outcome.consumed && live.is_some_and(PreviewSession::clear_hover) {
            outcome.dirty = true;
        }
        outcome
    }

    /// The wheel over the bar scrolls its node rows. `over_pill` says whether
    /// the pointer is inside the bar; `consumed` says whether the bar took it.
    pub fn scroll(&mut self, over_pill: bool, delta_y: f32) -> TransportOutcome {
        if !over_pill {
            return TransportOutcome::default();
        }
        let last_row = max_scroll_rows(self.strips.len());
        let rows = if delta_y > 0.0 {
            self.scroll_rows.saturating_add(1)
        } else if delta_y < 0.0 {
            self.scroll_rows.saturating_sub(1)
        } else {
            self.scroll_rows
        }
        .min(last_row);
        let mut outcome = TransportOutcome {
            consumed: true,
            ..TransportOutcome::default()
        };
        if rows != self.scroll_rows {
            self.scroll_rows = rows;
            outcome.dirty = true;
        }
        outcome
    }

    /// A key, by `preview_dispatch_key`'s name for it. Acts only while the bar
    /// has focus (so it never takes a key from Preview content); Escape is not
    /// a bar key and keeps exiting Preview. `consumed` says whether the bar used it.
    pub fn key(&mut self, env: TransportEnv<'_>, key: &str, shift: bool) -> TransportOutcome {
        let live_present = env.live.is_some();
        if !self.has_focus(env.editor, live_present, env.slideshow_active) {
            return TransportOutcome::default();
        }
        let Some(action) = key_value(key).and_then(|value| key_to_action(&value, shift)) else {
            return TransportOutcome::default();
        };
        let mut outcome = self.apply(
            env,
            match action {
                TransportKeyAction::TogglePlay => TransportCommand::PlayPause,
                TransportKeyAction::StepBy(delta_ms) => TransportCommand::StepBy(delta_ms),
                TransportKeyAction::JumpToStart => TransportCommand::JumpToStart,
                TransportKeyAction::JumpToEnd => TransportCommand::JumpToEnd,
            },
        );
        outcome.consumed = true;
        outcome
    }
}
