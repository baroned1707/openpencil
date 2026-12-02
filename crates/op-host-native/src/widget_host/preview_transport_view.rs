//! Paint glue of the Preview transport bar: builds the bar's view from the
//! host and paints it next to the device switcher.

use crate::widget_host::mode_transition_host::host_motion_preference;
use crate::widget_host::WidgetHostNative;
use jian_ops_schema::motion::MotionPreference;
use op_editor_host_core::preview_transport::BarContext;
use op_editor_ui::widgets::preview_transport_bar::PreviewTransportView;
use op_editor_ui::widgets::PaintCx;
use op_editor_ui::Rect;

impl WidgetHostNative {
    /// Run `use_view` with the bar's view, or return `None` when the bar is
    /// not on screen (no Preview, a slideshow, or nothing animated).
    pub(in crate::widget_host) fn with_transport_view<R>(
        &self,
        use_view: impl FnOnce(&PreviewTransportView<'_>) -> R,
    ) -> Option<R> {
        let context = BarContext {
            live_present: self.preview.is_some(),
            slideshow_active: self.preview_slideshow_active(),
            reduced_motion: host_motion_preference(self.editor_state.editor_ui.reduced_motion)
                == MotionPreference::Reduced,
        };
        self.preview_transport
            .with_view(&self.editor_state, context, use_view)
    }

    /// Per-frame work before Preview paints: project the strips of a changed
    /// document and bring the review session to the playhead.
    pub(in crate::widget_host) fn transport_frame_begin(&mut self) {
        let outcome = self.with_transport(|controller, env| controller.frame_begin(env));
        self.transport_finish(outcome);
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
