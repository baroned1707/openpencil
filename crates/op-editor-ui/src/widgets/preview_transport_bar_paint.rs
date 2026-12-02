//! Paint half of the Preview transport bar; geometry comes from the shared layout.

use super::{
    format_time, ms_to_ruler_x, speed_label, strip_bar_rect, PreviewTransportView, StripLane,
    TransportHit, TransportLayout, THUMB_DIAMETER,
};
use op_editor_core::editor_ui_state::PreviewTransportMode;

use crate::widgets::file_menu::popup::paint_popup_surface;
use crate::widgets::text_metrics::{self, CHROME_FONT_FAMILY};
use crate::widgets::PaintCx;
use crate::{Color, Point2D, Rect, TextLayout, Theme};

const PILL_RADIUS: f32 = 12.0;
const BUTTON_RADIUS: f32 = 8.0;
const BAR_RADIUS: f32 = 3.0;
const LABEL_FONT_SIZE: f32 = 11.0;
const GLYPH_SIZE: f32 = 14.0;
const GLYPH_VIEWBOX: f32 = 24.0;
const PAUSE_BAR_WIDTH: f32 = 4.0;
const PAUSE_BAR_GAP: f32 = 4.0;
const TRACK_THICKNESS: f32 = 4.0;
/// How far the drag halo reaches beyond the thumb.
const HALO_GROW: f32 = 4.0;
const HALO_ALPHA: f32 = 0.35;
const BAR_ALPHA: f32 = 0.75;
const PLAYHEAD_LINE_ALPHA: f32 = 0.6;
/// Filled triangle (Material "play_arrow", 24 px viewbox).
const PLAY_GLYPH_PATH: &str = "M8 5v14l11-7z";
/// Filled circular arrow (Material "replay", 24 px viewbox).
const RESTART_GLYPH_PATH: &str =
    "M12 5V1L7 6l5 5V7c3.31 0 6 2.69 6 6s-2.69 6-6 6-6-2.69-6-6H4c0 4.42 3.58 8 8 8s8-3.58 8-8-3.58-8-8-8z";

/// Where text is placed inside its rectangle.
#[derive(Clone, Copy, PartialEq, Eq)]
enum TextAlign {
    Start,
    Center,
    End,
}

impl PreviewTransportView<'_> {
    /// Paint the bar inside `canvas`; paints nothing when the bar is hidden.
    pub fn paint(&self, cx: &mut PaintCx<'_>, canvas: Rect, theme: &Theme) {
        let Some(layout) = self.layout(canvas) else {
            return;
        };
        paint_popup_surface(cx.backend, theme, layout.pill, PILL_RADIUS);
        self.paint_controls(cx, &layout, theme);
        self.paint_status(cx, &layout, theme);
        self.paint_ruler(cx, &layout, theme);
        self.paint_strips(cx, &layout, theme);
    }

    /// Whether the pointer hovers or holds `hit`.
    fn is_engaged(&self, hit: TransportHit) -> bool {
        self.hover == hit || self.pressed == hit
    }

    fn paint_controls(&self, cx: &mut PaintCx<'_>, layout: &TransportLayout, theme: &Theme) {
        let glyph_color = theme.foreground;

        self.paint_button_wash(cx, theme, TransportHit::PlayPause, layout.play_pause);
        if self.state.playing {
            paint_pause_glyph(cx, layout.play_pause, glyph_color);
        } else {
            paint_path_glyph(cx, PLAY_GLYPH_PATH, layout.play_pause, glyph_color);
        }
        self.paint_button_wash(cx, theme, TransportHit::Restart, layout.restart);
        paint_path_glyph(cx, RESTART_GLYPH_PATH, layout.restart, glyph_color);

        if let Some(live) = layout.live {
            let fill = if self.is_engaged(TransportHit::Live) {
                theme.accent
            } else {
                theme.secondary
            };
            cx.backend.fill_round_rect(live, BUTTON_RADIUS, fill);
            paint_text(
                cx,
                self.labels.live,
                live,
                theme.secondary_foreground,
                TextAlign::Center,
            );
        }

        for (speed, rect) in layout.speeds {
            let hit = TransportHit::Speed(speed);
            let (fill, text_color) = if self.state.speed == speed {
                (Some(theme.accent), theme.accent_foreground)
            } else if self.is_engaged(hit) {
                (Some(theme.muted), theme.foreground)
            } else {
                (None, theme.foreground)
            };
            if let Some(color) = fill {
                cx.backend.fill_round_rect(rect, BUTTON_RADIUS, color);
            }
            paint_text(cx, speed_label(speed), rect, text_color, TextAlign::Center);
        }

        paint_text(
            cx,
            &format_time(self.state.playhead_ms),
            layout.readout,
            theme.foreground,
            TextAlign::End,
        );
    }

    /// Hover / pressed wash behind an icon button.
    fn paint_button_wash(
        &self,
        cx: &mut PaintCx<'_>,
        theme: &Theme,
        hit: TransportHit,
        rect: Rect,
    ) {
        if self.is_engaged(hit) {
            cx.backend.fill_round_rect(rect, BUTTON_RADIUS, theme.muted);
        }
    }

    fn paint_status(&self, cx: &mut PaintCx<'_>, layout: &TransportLayout, theme: &Theme) {
        let review_notice =
            (self.state.mode == PreviewTransportMode::Review).then_some(self.labels.review_notice);
        if let Some(notice) = self.notice.or(review_notice) {
            paint_text(
                cx,
                notice,
                layout.notice,
                theme.status_warning,
                TextAlign::Start,
            );
        }
        if let Some(chip) = layout.chip {
            let fill = if self.is_engaged(TransportHit::Chip) {
                theme.accent
            } else {
                theme.secondary
            };
            cx.backend.fill_round_rect(chip, BUTTON_RADIUS, fill);
            paint_text(
                cx,
                self.labels.reduced_motion,
                chip,
                theme.secondary_foreground,
                TextAlign::Center,
            );
        }
    }

    fn paint_ruler(&self, cx: &mut PaintCx<'_>, layout: &TransportLayout, theme: &Theme) {
        let track = layout.track;
        let centre_y = track.origin.y + track.size.y / 2.0;
        let bar = Rect {
            origin: Point2D::new(track.origin.x, centre_y - TRACK_THICKNESS / 2.0),
            size: Point2D::new(track.size.x, TRACK_THICKNESS),
        };
        cx.backend
            .fill_round_rect(bar, TRACK_THICKNESS / 2.0, theme.muted);

        let thumb_x = ms_to_ruler_x(self.state.playhead_ms, track, self.state.ruler_ms);
        let filled = Rect {
            origin: bar.origin,
            size: Point2D::new((thumb_x - bar.origin.x).max(0.0), TRACK_THICKNESS),
        };
        if filled.size.x > 0.0 {
            cx.backend
                .fill_round_rect(filled, TRACK_THICKNESS / 2.0, theme.primary);
        }

        let thumb = Rect {
            origin: Point2D::new(
                thumb_x - THUMB_DIAMETER / 2.0,
                centre_y - THUMB_DIAMETER / 2.0,
            ),
            size: Point2D::new(THUMB_DIAMETER, THUMB_DIAMETER),
        };
        if self.state.dragging {
            let halo = Rect {
                origin: Point2D::new(thumb.origin.x - HALO_GROW, thumb.origin.y - HALO_GROW),
                size: Point2D::new(
                    THUMB_DIAMETER + HALO_GROW * 2.0,
                    THUMB_DIAMETER + HALO_GROW * 2.0,
                ),
            };
            cx.backend
                .fill_oval(halo, theme.ring.with_alpha(HALO_ALPHA));
        }
        cx.backend.fill_oval(thumb, theme.primary);
    }

    fn paint_strips(&self, cx: &mut PaintCx<'_>, layout: &TransportLayout, theme: &Theme) {
        let ruler_ms = self.state.ruler_ms;
        paint_text(
            cx,
            self.labels.strips_summary,
            layout.summary.name,
            theme.muted_foreground,
            TextAlign::Start,
        );
        cx.backend
            .fill_round_rect(layout.summary.lane, BAR_RADIUS, theme.muted);

        for row in &layout.rows {
            let Some(strip) = self.strips.get(row.strip_index) else {
                continue;
            };
            let name = self
                .strip_labels
                .get(row.strip_index)
                .copied()
                .unwrap_or(strip.node_id.as_str());
            paint_text(
                cx,
                name,
                row.cells.name,
                theme.muted_foreground,
                TextAlign::Start,
            );
            let StripLane { lane, .. } = row.cells;
            let bar = strip_bar_rect(lane, strip, ruler_ms);
            if strip.end_ms <= strip.start_ms {
                cx.backend.fill_rect(bar, theme.primary);
            } else {
                cx.backend
                    .fill_round_rect(bar, BAR_RADIUS, theme.primary.with_alpha(BAR_ALPHA));
            }
        }

        let last_row = layout.rows.last().map_or(layout.summary, |row| row.cells);
        let line_x = ms_to_ruler_x(self.state.playhead_ms, layout.track, ruler_ms);
        cx.backend.stroke_line(
            Point2D::new(line_x, layout.summary.lane.origin.y),
            Point2D::new(line_x, last_row.lane.origin.y + last_row.lane.size.y),
            theme.primary.with_alpha(PLAYHEAD_LINE_ALPHA),
            1.0,
        );
    }
}

/// Two vertical bars centred in `button`.
fn paint_pause_glyph(cx: &mut PaintCx<'_>, button: Rect, color: Color) {
    let total_width = PAUSE_BAR_WIDTH * 2.0 + PAUSE_BAR_GAP;
    let left = button.origin.x + (button.size.x - total_width) / 2.0;
    let top = button.origin.y + (button.size.y - GLYPH_SIZE) / 2.0;
    for index in 0..2 {
        let bar = Rect {
            origin: Point2D::new(left + (PAUSE_BAR_WIDTH + PAUSE_BAR_GAP) * index as f32, top),
            size: Point2D::new(PAUSE_BAR_WIDTH, GLYPH_SIZE),
        };
        cx.backend.fill_rect(bar, color);
    }
}

/// A filled 24-unit-viewbox path scaled to `GLYPH_SIZE` and centred in `button`.
fn paint_path_glyph(cx: &mut PaintCx<'_>, path: &str, button: Rect, color: Color) {
    let top_left = Point2D::new(
        button.origin.x + (button.size.x - GLYPH_SIZE) / 2.0,
        button.origin.y + (button.size.y - GLYPH_SIZE) / 2.0,
    );
    cx.backend
        .fill_svg_path(path, top_left, GLYPH_SIZE, GLYPH_VIEWBOX, color);
}

/// One line of chrome text inside `rect`, ellipsised to fit and vertically centred.
fn paint_text(cx: &mut PaintCx<'_>, text: &str, rect: Rect, color: Color, align: TextAlign) {
    let fitted = text_metrics::fit_chrome(cx.backend, text, rect.size.x, LABEL_FONT_SIZE);
    if fitted.is_empty() {
        return;
    }
    let width = text_metrics::measure_chrome(cx.backend, &fitted, LABEL_FONT_SIZE);
    let x = match align {
        TextAlign::Start => rect.origin.x,
        TextAlign::Center => rect.origin.x + (rect.size.x - width) / 2.0,
        TextAlign::End => rect.origin.x + rect.size.x - width,
    };
    let layout = TextLayout::single_run(
        &fitted,
        CHROME_FONT_FAMILY,
        LABEL_FONT_SIZE,
        color.to_jian(),
        Point2D::new(0.0, 0.0),
    );
    let baseline_y = jian_widgets::centered_text_baseline_y(rect, LABEL_FONT_SIZE);
    cx.backend.draw_text(&layout, Point2D::new(x, baseline_y));
}
