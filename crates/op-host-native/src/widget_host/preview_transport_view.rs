//! Paint glue of the Preview transport bar: builds the bar's view from the
//! host and paints it next to the device switcher.

use crate::widget_host::mode_transition_host::host_motion_preference;
use crate::widget_host::WidgetHostNative;
use jian_ops_schema::motion::MotionPreference;
use op_editor_ui::widgets::preview_transport_bar::{
    PreviewTransportView, TransportHit, TransportLabels,
};
use op_editor_ui::widgets::PaintCx;
use op_editor_ui::Rect;

impl WidgetHostNative {
    /// Texts of the bar in the editor's locale.
    fn transport_labels(&self) -> TransportLabels<'static> {
        let locale = self.editor_state.editor_ui.effective_locale();
        TransportLabels {
            play: op_i18n::translate(locale, "preview.transport.play"),
            pause: op_i18n::translate(locale, "preview.transport.pause"),
            restart: op_i18n::translate(locale, "preview.transport.restart"),
            live: op_i18n::translate(locale, "preview.transport.live"),
            review_notice: op_i18n::translate(locale, "preview.transport.reviewNotice"),
            reduced_motion: op_i18n::translate(locale, "preview.transport.reducedMotion"),
            strips_summary: op_i18n::translate(locale, "preview.transport.stripsSummary"),
        }
    }

    /// Run `use_view` with the bar's view, or return `None` when the bar is
    /// not on screen (no Preview, a slideshow, or nothing animated).
    pub(in crate::widget_host) fn with_transport_view<R>(
        &self,
        use_view: impl FnOnce(&PreviewTransportView<'_>) -> R,
    ) -> Option<R> {
        if !self.transport_visible() {
            return None;
        }
        let host = &self.preview_transport;
        let strip_labels: Vec<&str> = host.strip_names.iter().map(String::as_str).collect();
        let notice = host.build_failed.then(|| {
            op_i18n::translate(
                self.editor_state.editor_ui.effective_locale(),
                "preview.transport.buildFailed",
            )
        });
        let view = PreviewTransportView {
            state: &self.editor_state.editor_ui.preview_transport,
            strips: &host.strips,
            strip_labels: &strip_labels,
            labels: self.transport_labels(),
            reduced_motion: host_motion_preference(self.editor_state.editor_ui.reduced_motion)
                == MotionPreference::Reduced,
            notice,
            scroll_rows: host.scroll_rows,
            hover: host.hover.unwrap_or(TransportHit::None),
            pressed: host.pressed.unwrap_or(TransportHit::None),
        };
        Some(use_view(&view))
    }

    /// Per-frame work before Preview paints: project the strips of a changed
    /// document and bring the review session to the playhead.
    pub(in crate::widget_host) fn transport_frame_begin(&mut self) {
        if self.preview.is_some() {
            self.transport_sync_strips();
            self.transport_sync_review();
        }
    }

    /// Paint the bar over the Preview content.
    pub(crate) fn paint_preview_transport(
        &self,
        frame_backend: &mut dyn op_editor_ui::RenderBackend,
        canvas_rect: Rect,
    ) {
        let mut cx = PaintCx {
            backend: frame_backend,
        };
        self.with_transport_view(|view| view.paint(&mut cx, canvas_rect, &self.theme));
    }
}
