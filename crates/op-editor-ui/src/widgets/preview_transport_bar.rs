//! Floating Preview transport bar: the pure view, layout and hit-testing.
//!
//! The bar is a pill at the bottom of the canvas with a control row (play,
//! restart, live, speed, time), a status row (review notice, reduced-motion
//! chip), a draggable ruler and read-only motion strips. It owns no state and
//! never touches a session: the caller passes everything in a
//! [`PreviewTransportView`], and paint and hit-testing share one layout, the
//! same split as `preview_device_switcher.rs`.

use jian_core::gesture::{KeyValue, NamedKey};
use op_editor_core::editor_ui_state::preview_transport::{PAGE_STEP_MS, STEP_MS};
use op_editor_core::editor_ui_state::{PlaybackSpeed, PreviewTransportMode, PreviewTransportState};
use op_editor_core::motion_timeline_projection::TimelineStrip;

use crate::{Point2D, Rect};

#[path = "preview_transport_bar_paint.rs"]
mod paint;

/// Widest the pill ever gets.
const PILL_MAX_WIDTH: f32 = 640.0;
/// Space kept free on each side of the pill inside the canvas.
const CANVAS_SIDE_MARGIN: f32 = 16.0;
/// Space kept free between the pill and the bottom canvas edge.
const BOTTOM_MARGIN: f32 = 12.0;
/// Below this pill width the bar cannot hold its controls and is hidden.
const PILL_MIN_WIDTH: f32 = 200.0;
const PADDING: f32 = 8.0;
const ROW_GAP: f32 = 4.0;
const CONTROL_HEIGHT: f32 = 28.0;
const ICON_BUTTON_SIZE: f32 = 28.0;
const LIVE_WIDTH: f32 = 40.0;
const SPEED_WIDTH: f32 = 30.0;
const SPEED_HEIGHT: f32 = 24.0;
const READOUT_WIDTH: f32 = 56.0;
const CHIP_WIDTH: f32 = 112.0;
const STATUS_HEIGHT: f32 = 16.0;
const RULER_HEIGHT: f32 = 20.0;
const THUMB_DIAMETER: f32 = 12.0;
const STRIP_ROW_HEIGHT: f32 = 14.0;
const STRIP_ROW_GAP: f32 = 2.0;
/// Widest the node-name column in front of the strip lanes gets.
const NAME_COLUMN_MAX_WIDTH: f32 = 96.0;
/// Share of the inner width the node-name column may take.
const NAME_COLUMN_SHARE: f32 = 0.3;
/// Width of the tick drawn for a strip that starts and ends at the same time.
const TICK_WIDTH: f32 = 2.0;
/// Inner width from which all controls fit on one row: both icon buttons, Live,
/// the four speed segments and the readout, with six gaps between them.
const WIDE_INNER_WIDTH: f32 =
    ICON_BUTTON_SIZE * 2.0 + LIVE_WIDTH + SPEED_WIDTH * 4.0 + READOUT_WIDTH + ROW_GAP * 6.0;

/// How many node rows the strips area shows at most.
pub const MAX_VISIBLE_ROWS: usize = 4;

/// What a point on the bar means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransportHit {
    /// The play / pause toggle.
    PlayPause,
    /// The restart button.
    Restart,
    /// The button that leaves Review (only present in Review).
    Live,
    /// One of the speed segments.
    Speed(PlaybackSpeed),
    /// The ruler, at this time in milliseconds (clamped to the ruler).
    RulerAt(u64),
    /// The reduced-motion chip.
    Chip,
    /// Nothing interactive.
    None,
}

/// What a key does to the transport; the caller applies it to its state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransportKeyAction {
    /// Space: play when paused, pause when playing.
    TogglePlay,
    /// Arrow and Page keys: move the playhead by this many milliseconds.
    StepBy(i64),
    /// Home: jump to the start of the ruler.
    JumpToStart,
    /// End: jump to the end of the ruler.
    JumpToEnd,
}

/// Every visible text of the bar, supplied by the caller so it can be localised.
#[derive(Debug, Clone, Copy)]
pub struct TransportLabels<'a> {
    /// Name of the play button (shown while paused).
    pub play: &'a str,
    /// Name of the pause button (shown while playing).
    pub pause: &'a str,
    /// Name of the restart button.
    pub restart: &'a str,
    /// Text of the button that leaves Review.
    pub live: &'a str,
    /// Notice shown in Review, such as "Review: not interactive".
    pub review_notice: &'a str,
    /// Text of the reduced-motion chip.
    pub reduced_motion: &'a str,
    /// Title of the summary row of the strips.
    pub strips_summary: &'a str,
}

/// Everything the bar needs to lay out, paint and hit-test one frame.
pub struct PreviewTransportView<'a> {
    /// Transport state: mode, play / pause, playhead, speed, drag, ruler length.
    pub state: &'a PreviewTransportState,
    /// Every strip of the timeline, in document order.
    pub strips: &'a [TimelineStrip],
    /// Node name of each strip, index for index; a missing entry falls back to the node id.
    pub strip_labels: &'a [&'a str],
    /// Visible texts.
    pub labels: TransportLabels<'a>,
    /// Whether the host asks for reduced motion (shows the chip).
    pub reduced_motion: bool,
    /// A one-line notice shown in place of the review notice (for example
    /// when a review could not be built and the bar stayed in Live).
    pub notice: Option<&'a str>,
    /// Index of the first visible node row.
    pub scroll_rows: usize,
    /// Region under the cursor ([`TransportHit::None`] for none).
    pub hover: TransportHit,
    /// Region held down by the pointer ([`TransportHit::None`] for none).
    pub pressed: TransportHit,
}

/// A name cell and the lane its bar is drawn in (the lane spans the ruler track).
#[derive(Debug, Clone, Copy)]
pub struct StripLane {
    /// Where the node name (or summary title) is written.
    pub name: Rect,
    /// Horizontal extent of the ruler track, at this row's height.
    pub lane: Rect,
}

/// One visible node row.
#[derive(Debug, Clone, Copy)]
pub struct StripRow {
    /// Index into the view's `strips`.
    pub strip_index: usize,
    /// Cells of the row.
    pub cells: StripLane,
}

/// Every rectangle of the bar for one canvas and view.
#[derive(Debug, Clone)]
pub struct TransportLayout {
    /// The floating pill.
    pub pill: Rect,
    /// Play / pause toggle.
    pub play_pause: Rect,
    /// Restart button.
    pub restart: Rect,
    /// Live button, present in Review only.
    pub live: Option<Rect>,
    /// Speed segments in `PlaybackSpeed::PRESETS` order.
    pub speeds: [(PlaybackSpeed, Rect); 4],
    /// Current time readout.
    pub readout: Rect,
    /// Review notice area (left of the status row).
    pub notice: Rect,
    /// Reduced-motion chip, present when the view asks for it.
    pub chip: Option<Rect>,
    /// Ruler row including the room the thumb overhangs at both ends.
    pub ruler_row: Rect,
    /// Horizontal ruler extent; time maps linearly onto it.
    pub track: Rect,
    /// Summary row, spanning the whole ruler.
    pub summary: StripLane,
    /// Visible node rows.
    pub rows: Vec<StripRow>,
}

impl TransportLayout {
    /// Every clickable region; none overlaps another. The ruler's time is a placeholder here.
    pub fn regions(&self) -> Vec<(TransportHit, Rect)> {
        let mut regions = vec![
            (TransportHit::PlayPause, self.play_pause),
            (TransportHit::Restart, self.restart),
        ];
        if let Some(live) = self.live {
            regions.push((TransportHit::Live, live));
        }
        regions.extend(
            self.speeds
                .iter()
                .map(|(speed, rect)| (TransportHit::Speed(*speed), *rect)),
        );
        if let Some(chip) = self.chip {
            regions.push((TransportHit::Chip, chip));
        }
        regions.push((TransportHit::RulerAt(0), self.ruler_row));
        regions
    }
}

/// Half-open containment, so rectangles that touch never both claim an edge.
fn contains(rect: Rect, point: Point2D) -> bool {
    point.x >= rect.origin.x
        && point.x < rect.origin.x + rect.size.x
        && point.y >= rect.origin.y
        && point.y < rect.origin.y + rect.size.y
}

fn rect(x: f32, y: f32, width: f32, height: f32) -> Rect {
    Rect {
        origin: Point2D::new(x, y),
        size: Point2D::new(width, height),
    }
}

/// Map an x position to a time on the ruler; positions outside the track
/// clamp to the ends and a NaN position maps to 0.
pub fn ruler_x_to_ms(x: f32, track: Rect, ruler_ms: u64) -> u64 {
    if ruler_ms == 0 || x.is_nan() || track.size.x <= 0.0 {
        return 0;
    }
    let fraction = (f64::from(x - track.origin.x) / f64::from(track.size.x)).clamp(0.0, 1.0);
    (fraction * ruler_ms as f64).round() as u64
}

/// Map a time to an x position on the track (the inverse of [`ruler_x_to_ms`]);
/// times past the ruler end sit on its end.
pub fn ms_to_ruler_x(ms: u64, track: Rect, ruler_ms: u64) -> f32 {
    if ruler_ms == 0 {
        return track.origin.x;
    }
    let fraction = ms.min(ruler_ms) as f64 / ruler_ms as f64;
    track.origin.x + (fraction * f64::from(track.size.x)) as f32
}

/// The rectangle of a strip's bar inside its lane: from `start_ms` to
/// `end_ms` on the ruler scale, never narrower than a tick, never outside the lane.
pub fn strip_bar_rect(lane: Rect, strip: &TimelineStrip, ruler_ms: u64) -> Rect {
    let start_x = ms_to_ruler_x(strip.start_ms, lane, ruler_ms);
    let end_x = ms_to_ruler_x(strip.end_ms, lane, ruler_ms);
    let width = (end_x - start_x).max(TICK_WIDTH).min(lane.size.x);
    let left = start_x.min(lane.origin.x + lane.size.x - width);
    rect(left, lane.origin.y, width, lane.size.y)
}

/// Time shown in the readout, such as `1.200 s`.
pub fn format_time(ms: u64) -> String {
    format!("{}.{:03} s", ms / 1000, ms % 1000)
}

/// Text of a speed segment, such as `0.25x`.
pub fn speed_label(speed: PlaybackSpeed) -> &'static str {
    match speed {
        PlaybackSpeed::Normal => "1x",
        PlaybackSpeed::Half => "0.5x",
        PlaybackSpeed::Quarter => "0.25x",
        PlaybackSpeed::Tenth => "0.1x",
    }
}

/// The highest `scroll_rows` that still fills the visible rows.
pub fn max_scroll_rows(strip_count: usize) -> usize {
    strip_count.saturating_sub(MAX_VISIBLE_ROWS)
}

/// The keyboard contract of the bar. Space toggles play; Left / Right step 100 ms
/// (Shift makes it a page step); Page Up / Page Down step 1 s forward / back;
/// Home / End jump to the ends. Whether the bar has focus is the host's decision.
pub fn key_to_action(key: &KeyValue, shift: bool) -> Option<TransportKeyAction> {
    let arrow_step = if shift { PAGE_STEP_MS } else { STEP_MS };
    match key {
        KeyValue::Named(NamedKey::Space) | KeyValue::Char(' ') => {
            Some(TransportKeyAction::TogglePlay)
        }
        KeyValue::Named(NamedKey::ArrowLeft) => Some(TransportKeyAction::StepBy(-arrow_step)),
        KeyValue::Named(NamedKey::ArrowRight) => Some(TransportKeyAction::StepBy(arrow_step)),
        KeyValue::Named(NamedKey::PageUp) => Some(TransportKeyAction::StepBy(PAGE_STEP_MS)),
        KeyValue::Named(NamedKey::PageDown) => Some(TransportKeyAction::StepBy(-PAGE_STEP_MS)),
        KeyValue::Named(NamedKey::Home) => Some(TransportKeyAction::JumpToStart),
        KeyValue::Named(NamedKey::End) => Some(TransportKeyAction::JumpToEnd),
        _ => None,
    }
}

impl<'a> PreviewTransportView<'a> {
    /// Whether the bar is in Review (shows the Live button and the notice).
    fn in_review(&self) -> bool {
        self.state.mode == PreviewTransportMode::Review
    }

    /// The text that names a region, for tooltips and accessibility; the speed
    /// segments and the ruler have no caller-supplied name.
    pub fn label_for(&self, hit: TransportHit) -> Option<&'a str> {
        match hit {
            TransportHit::PlayPause if self.state.playing => Some(self.labels.pause),
            TransportHit::PlayPause => Some(self.labels.play),
            TransportHit::Restart => Some(self.labels.restart),
            TransportHit::Live => Some(self.labels.live),
            TransportHit::Chip => Some(self.labels.reduced_motion),
            TransportHit::Speed(_) | TransportHit::RulerAt(_) | TransportHit::None => None,
        }
    }

    /// The layout for `canvas`, or `None` when the bar is hidden (empty ruler)
    /// or the canvas is too small to hold it.
    pub fn layout(&self, canvas: Rect) -> Option<TransportLayout> {
        if self.state.ruler_ms == 0 {
            return None;
        }
        let pill_width = (canvas.size.x - CANVAS_SIDE_MARGIN * 2.0).min(PILL_MAX_WIDTH);
        if pill_width < PILL_MIN_WIDTH {
            return None;
        }
        let inner_width = pill_width - PADDING * 2.0;
        let compact = inner_width < WIDE_INNER_WIDTH;
        let scroll = self.scroll_rows.min(max_scroll_rows(self.strips.len()));
        let mut row_count = MAX_VISIBLE_ROWS.min(self.strips.len() - scroll);
        let height_of = |rows: usize| pill_height(compact, rows);
        while row_count > 0 && height_of(row_count) > canvas.size.y - BOTTOM_MARGIN {
            row_count -= 1;
        }
        let pill_height = height_of(row_count);
        if pill_height > canvas.size.y - BOTTOM_MARGIN {
            return None;
        }
        let pill = rect(
            canvas.origin.x + (canvas.size.x - pill_width) / 2.0,
            canvas.origin.y + canvas.size.y - BOTTOM_MARGIN - pill_height,
            pill_width,
            pill_height,
        );
        Some(self.place(pill, compact, scroll, row_count))
    }

    /// Place every region inside `pill`, top to bottom.
    fn place(&self, pill: Rect, compact: bool, scroll: usize, row_count: usize) -> TransportLayout {
        let left = pill.origin.x + PADDING;
        let inner_width = pill.size.x - PADDING * 2.0;
        let right = left + inner_width;
        let mut y = pill.origin.y + PADDING;

        let play_pause = rect(left, y, ICON_BUTTON_SIZE, ICON_BUTTON_SIZE);
        let restart = rect(
            left + ICON_BUTTON_SIZE + ROW_GAP,
            y,
            ICON_BUTTON_SIZE,
            ICON_BUTTON_SIZE,
        );
        let mut cursor_x = restart.origin.x + ICON_BUTTON_SIZE + ROW_GAP;
        let live = self.in_review().then(|| {
            let live = rect(cursor_x, y, LIVE_WIDTH, CONTROL_HEIGHT);
            cursor_x += LIVE_WIDTH + ROW_GAP;
            live
        });
        let readout = rect(right - READOUT_WIDTH, y, READOUT_WIDTH, CONTROL_HEIGHT);
        let (speed_x, speed_y) = if compact {
            y += CONTROL_HEIGHT + ROW_GAP;
            (left, y)
        } else {
            (
                cursor_x + ROW_GAP * 2.0,
                y + (CONTROL_HEIGHT - SPEED_HEIGHT) / 2.0,
            )
        };
        let speeds = [0_usize, 1, 2, 3].map(|index| {
            (
                PlaybackSpeed::PRESETS[index],
                rect(
                    speed_x + SPEED_WIDTH * index as f32,
                    speed_y,
                    SPEED_WIDTH,
                    SPEED_HEIGHT,
                ),
            )
        });
        y += if compact {
            SPEED_HEIGHT
        } else {
            CONTROL_HEIGHT
        } + ROW_GAP;

        let chip = self
            .reduced_motion
            .then(|| rect(right - CHIP_WIDTH, y, CHIP_WIDTH, STATUS_HEIGHT));
        let notice_width = if chip.is_some() {
            inner_width - CHIP_WIDTH - ROW_GAP
        } else {
            inner_width
        };
        let notice = rect(left, y, notice_width, STATUS_HEIGHT);
        y += STATUS_HEIGHT + ROW_GAP;

        let name_width = NAME_COLUMN_MAX_WIDTH.min(inner_width * NAME_COLUMN_SHARE);
        let track_left = left + name_width + THUMB_DIAMETER / 2.0;
        let track_right = right - THUMB_DIAMETER / 2.0;
        let track = rect(track_left, y, track_right - track_left, RULER_HEIGHT);
        let ruler_row = rect(
            track_left - THUMB_DIAMETER / 2.0,
            y,
            track.size.x + THUMB_DIAMETER,
            RULER_HEIGHT,
        );
        y += RULER_HEIGHT + ROW_GAP;

        let lane_at = |row_y: f32| StripLane {
            name: rect(left, row_y, name_width, STRIP_ROW_HEIGHT),
            lane: rect(track_left, row_y, track.size.x, STRIP_ROW_HEIGHT),
        };
        let summary = lane_at(y);
        y += STRIP_ROW_HEIGHT;
        let rows = (0..row_count)
            .map(|offset| {
                y += STRIP_ROW_GAP;
                let cells = lane_at(y);
                y += STRIP_ROW_HEIGHT;
                StripRow {
                    strip_index: scroll + offset,
                    cells,
                }
            })
            .collect();

        TransportLayout {
            pill,
            play_pause,
            restart,
            live,
            speeds,
            readout,
            notice,
            chip,
            ruler_row,
            track,
            summary,
            rows,
        }
    }

    /// What lies under `point`; [`TransportHit::None`] outside every region or when hidden.
    pub fn hit_test(&self, canvas: Rect, point: Point2D) -> TransportHit {
        let Some(layout) = self.layout(canvas) else {
            return TransportHit::None;
        };
        for (hit, region) in layout.regions() {
            if contains(region, point) {
                return match hit {
                    TransportHit::RulerAt(_) => TransportHit::RulerAt(ruler_x_to_ms(
                        point.x,
                        layout.track,
                        self.state.ruler_ms,
                    )),
                    other => other,
                };
            }
        }
        TransportHit::None
    }

    /// The time under pointer x while a ruler drag runs, wherever the pointer is
    /// (a drag keeps following the pointer outside the ruler row); `None` when hidden.
    pub fn ruler_ms_at(&self, canvas: Rect, x: f32) -> Option<u64> {
        let layout = self.layout(canvas)?;
        Some(ruler_x_to_ms(x, layout.track, self.state.ruler_ms))
    }
}

/// Height of the pill for `row_count` node rows.
fn pill_height(compact: bool, row_count: usize) -> f32 {
    let control_rows = if compact {
        CONTROL_HEIGHT + ROW_GAP + SPEED_HEIGHT
    } else {
        CONTROL_HEIGHT
    };
    let node_rows = row_count as f32 * (STRIP_ROW_GAP + STRIP_ROW_HEIGHT);
    PADDING * 2.0
        + control_rows
        + ROW_GAP
        + STATUS_HEIGHT
        + ROW_GAP
        + RULER_HEIGHT
        + ROW_GAP
        + STRIP_ROW_HEIGHT
        + node_rows
}

#[cfg(test)]
#[path = "preview_transport_bar_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "preview_transport_bar_paint_tests.rs"]
mod paint_tests;
