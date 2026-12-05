//! Full-frame overlay painted while a `.fig` import runs on a worker thread —
//! split out of `paint.rs` for the 800-line ceiling.

use crate::widget_host::WidgetHostNative;
use crate::NativeFrameBackend;
use op_editor_ui::widgets::{PaintCx, Widget};
use op_editor_ui::{Point2D, Rect, RenderBackend};

impl WidgetHostNative {
    /// Dim the frame and draw the import-progress card. Used instead of the
    /// document paint so a CPU-heavy parse never rebuilds the old scene.
    pub(in crate::widget_host) fn paint_import_progress(
        &mut self,
        frame: &mut NativeFrameBackend<'_>,
        viewport_width: f32,
        viewport_height: f32,
    ) {
        use op_editor_ui::widgets::figma_import_progress::ImportProgressOverlay;
        frame.fill_rect(
            Rect {
                origin: Point2D::new(0.0, 0.0),
                size: Point2D::new(viewport_width, viewport_height),
            },
            op_editor_ui::Color {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.55,
            },
        );
        let overlay = ImportProgressOverlay::for_editor(&self.editor_state, self.now_ms);
        let rect = overlay.rect(viewport_width, viewport_height);
        let mut cx = PaintCx {
            backend: &mut *frame,
        };
        overlay.paint(&mut cx, rect);
    }
}
