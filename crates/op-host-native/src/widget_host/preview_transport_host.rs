//! Native glue of the Preview transport bar.
//!
//! The review-session lifecycle, the clock and the input routing live in
//! `op_editor_host_core::preview_transport` (shared with the web host). This
//! module lends that controller the native host's editor state, Live session
//! and clock, and turns its outcome flags into native effects: repaint requests
//! and dropping the Live runtime's pointer bookkeeping.

use super::WidgetHostNative;
use crate::preview::PreviewSession;
use op_editor_host_core::preview_transport::{
    PreviewTransportController, TransportEnv, TransportOutcome,
};

/// The bar's controller as the native host stores it.
pub(in crate::widget_host) type PreviewTransportHost = PreviewTransportController;

impl WidgetHostNative {
    /// Run `use_controller` with the controller and what it borrows from the host.
    pub(in crate::widget_host) fn with_transport<R>(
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

    /// Native effects of a controller outcome.
    pub(in crate::widget_host) fn transport_finish(
        &mut self,
        outcome: TransportOutcome,
    ) -> TransportOutcome {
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

    /// Re-project the strips when the document changed, and fit the ruler to them.
    #[cfg(all(test, not(target_os = "windows")))]
    pub(in crate::widget_host) fn transport_sync_strips(&mut self) {
        self.preview_transport.sync_strips(&mut self.editor_state);
    }

    /// Apply a command from the bar. Only state changes here; the review
    /// session catches up in the per-frame tick.
    #[cfg(all(test, not(target_os = "windows")))]
    pub(in crate::widget_host) fn transport_apply(
        &mut self,
        command: op_editor_host_core::preview_transport::TransportCommand,
    ) {
        let outcome = self.with_transport(|controller, env| controller.apply(env, command));
        self.transport_finish(outcome);
    }

    /// Per-frame step of the bar. Returns whether the frame needs a repaint.
    pub(in crate::widget_host) fn transport_tick(&mut self) -> bool {
        let outcome = self.with_transport(|controller, env| controller.tick(env));
        self.transport_finish(outcome).changed
    }

    /// Bring the review session to the playhead. Returns whether the shown frame changed.
    #[cfg(all(test, not(target_os = "windows")))]
    pub(in crate::widget_host) fn transport_sync_review_with(
        &mut self,
        build: impl FnOnce(
            &PreviewSession,
            u64,
        ) -> Result<PreviewSession, crate::preview::PreviewEnterError>,
    ) -> bool {
        let outcome =
            self.with_transport(|controller, env| controller.sync_review_with(env, build));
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

#[cfg(all(test, not(target_os = "windows")))]
#[path = "preview_transport_chat_tests.rs"]
mod chat_tests;
