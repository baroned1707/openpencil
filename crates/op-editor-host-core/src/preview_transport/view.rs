//! The bar's view: texts in the editor's locale and the data the widget paints.

use super::PreviewTransportController;
use jian_ops_schema::motion::MotionPreference;
use op_editor_core::editor_ui_state::preview_transport_input::TransportHit;
use op_editor_core::EditorState;
use op_editor_ui::widgets::preview_transport_bar::{PreviewTransportView, TransportLabels};
use op_editor_ui::{Point2D, Rect};
use op_preview_core::PreviewSession;

/// What the host reports about itself for building the bar's view.
#[derive(Clone, Copy)]
pub struct BarContext<'a> {
    /// The Live Preview session, or `None` when Preview is not running. Its
    /// motion rule (the document's request and the host preference it was
    /// built with) decides the "Reduce motion" chip on every host.
    pub live: Option<&'a PreviewSession>,
    /// A deck is presenting; the bar is not shown then.
    pub slideshow_active: bool,
}

/// The canvas rect the bar is laid out in: `canvas` without the band that the
/// StatusBar (`status_bar`, when the host paints one) takes at its bottom, so
/// the bar floats above the StatusBar instead of under it. Paint and every
/// hit test of the bar must use this one rect.
pub fn bar_stage(canvas: Rect, status_bar: Option<Rect>) -> Rect {
    let Some(status_bar) = status_bar else {
        return canvas;
    };
    let height = (status_bar.origin.y - canvas.origin.y).clamp(0.0, canvas.size.y);
    Rect {
        origin: canvas.origin,
        size: Point2D::new(canvas.size.x, height),
    }
}

/// Texts of the bar in the editor's locale.
fn labels(editor: &EditorState) -> TransportLabels<'static> {
    let locale = editor.editor_ui.effective_locale();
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

impl PreviewTransportController {
    /// Run `use_view` with the bar's view, or return `None` when the bar is
    /// not on screen (no Preview, a slideshow, or nothing animated).
    pub fn with_view<R>(
        &self,
        editor: &EditorState,
        context: BarContext<'_>,
        use_view: impl FnOnce(&PreviewTransportView<'_>) -> R,
    ) -> Option<R> {
        if !Self::visible(editor, context.live.is_some(), context.slideshow_active) {
            return None;
        }
        let strip_labels: Vec<&str> = self.strip_names.iter().map(String::as_str).collect();
        let notice = self.build_failed.then(|| {
            op_i18n::translate(
                editor.editor_ui.effective_locale(),
                "preview.transport.buildFailed",
            )
        });
        let view = PreviewTransportView {
            state: Self::state(editor),
            strips: &self.strips,
            strip_labels: &strip_labels,
            labels: labels(editor),
            reduced_motion: context.live.is_some_and(|live| {
                live.effective_motion_preference() == MotionPreference::Reduced
            }),
            notice,
            scroll_rows: self.scroll_rows,
            hover: self.hover.unwrap_or(TransportHit::None),
            pressed: self.pressed.unwrap_or(TransportHit::None),
        };
        Some(use_view(&view))
    }
}
