//! Layout, hit-testing, ruler mapping and key contract of the Preview transport bar.

use super::*;
use jian_core::gesture::{KeyValue, NamedKey};
use jian_ops_schema::motion::MotionTrigger;
use op_editor_core::editor_ui_state::{PlaybackSpeed, PreviewTransportMode, PreviewTransportState};
use op_editor_core::preview_timeline_projection::TimelineStrip;

pub(super) const RULER_MS: u64 = 5000;

pub(super) fn canvas_of(width: f32, height: f32) -> Rect {
    rect(100.0, 40.0, width, height)
}

pub(super) fn canvas() -> Rect {
    canvas_of(1000.0, 700.0)
}

pub(super) fn strip(node_id: &str, start_ms: u64, end_ms: u64) -> TimelineStrip {
    TimelineStrip {
        node_id: node_id.to_owned(),
        animation_index: 0,
        trigger: MotionTrigger::Mount,
        start_ms,
        iteration_ms: end_ms - start_ms,
        end_ms,
    }
}

/// Owned inputs of one view; tests tweak the fields, then call `view()`.
pub(super) struct Fixture {
    pub state: PreviewTransportState,
    pub strips: Vec<TimelineStrip>,
    pub strip_labels: Vec<&'static str>,
    pub reduced_motion: bool,
    pub notice: Option<&'static str>,
    pub scroll_rows: usize,
    pub hover: TransportHit,
    pub pressed: TransportHit,
}

impl Fixture {
    pub fn new() -> Self {
        let mut state = PreviewTransportState::default();
        state.set_ruler_ms(RULER_MS);
        Self {
            state,
            strips: vec![
                strip("a", 0, 1000),
                strip("b", 500, 2500),
                strip("c", 1000, 5000),
            ],
            strip_labels: vec!["Alpha", "Beta", "Gamma"],
            reduced_motion: false,
            notice: None,
            scroll_rows: 0,
            hover: TransportHit::None,
            pressed: TransportHit::None,
        }
    }

    /// The same fixture in Review (so the Live button and the notice show).
    pub fn review() -> Self {
        let mut fixture = Self::new();
        fixture.state.pause();
        fixture
    }

    pub fn view(&self) -> PreviewTransportView<'_> {
        PreviewTransportView {
            state: &self.state,
            strips: &self.strips,
            strip_labels: &self.strip_labels,
            labels: TransportLabels {
                play: "Play",
                pause: "Pause",
                restart: "Restart",
                live: "Live",
                review_notice: "Review: not interactive",
                reduced_motion: "Reduce motion",
                strips_summary: "All animations",
            },
            reduced_motion: self.reduced_motion,
            notice: self.notice,
            scroll_rows: self.scroll_rows,
            hover: self.hover,
            pressed: self.pressed,
        }
    }
}

fn centre(region: Rect) -> Point2D {
    Point2D::new(
        region.origin.x + region.size.x / 2.0,
        region.origin.y + region.size.y / 2.0,
    )
}

/// Whether two rectangles share interior area (touching edges do not count).
fn overlaps(first: Rect, second: Rect) -> bool {
    first.origin.x < second.origin.x + second.size.x
        && second.origin.x < first.origin.x + first.size.x
        && first.origin.y < second.origin.y + second.size.y
        && second.origin.y < first.origin.y + first.size.y
}

fn inside(inner: Rect, outer: Rect) -> bool {
    inner.origin.x >= outer.origin.x - 0.001
        && inner.origin.y >= outer.origin.y - 0.001
        && inner.origin.x + inner.size.x <= outer.origin.x + outer.size.x + 0.001
        && inner.origin.y + inner.size.y <= outer.origin.y + outer.size.y + 0.001
}

#[test]
fn layout_is_hidden_when_the_ruler_is_empty() {
    let mut fixture = Fixture::new();
    fixture.state.set_ruler_ms(0);
    let view = fixture.view();
    assert!(view.layout(canvas()).is_none());
    assert_eq!(
        view.hit_test(canvas(), Point2D::new(500.0, 700.0)),
        TransportHit::None
    );
    assert!(view.ruler_ms_at(canvas(), 500.0).is_none());
}

#[test]
fn layout_is_hidden_when_the_canvas_is_too_narrow_or_too_short() {
    let fixture = Fixture::new();
    assert!(fixture.view().layout(canvas_of(200.0, 700.0)).is_none());
    assert!(fixture.view().layout(canvas_of(1000.0, 60.0)).is_none());
}

#[test]
fn pill_is_centred_at_the_bottom_and_capped_at_640_wide() {
    let fixture = Fixture::new();
    let layout = fixture.view().layout(canvas()).unwrap();
    assert_eq!(layout.pill.size.x, 640.0);
    assert!((layout.pill.origin.x - (100.0 + (1000.0 - 640.0) / 2.0)).abs() < 0.01);
    assert!(
        (layout.pill.origin.y + layout.pill.size.y - (40.0 + 700.0 - BOTTOM_MARGIN)).abs() < 0.01
    );

    let narrow = fixture.view().layout(canvas_of(500.0, 700.0)).unwrap();
    assert_eq!(narrow.pill.size.x, 500.0 - 32.0);
}

#[test]
fn every_region_hits_its_own_variant_and_regions_never_overlap() {
    for (width, review, reduced_motion) in [
        (1000.0, false, false),
        (1000.0, true, true),
        (300.0, true, true),
        (232.0, true, true),
    ] {
        let mut fixture = if review {
            Fixture::review()
        } else {
            Fixture::new()
        };
        fixture.reduced_motion = reduced_motion;
        let view = fixture.view();
        let canvas = canvas_of(width, 700.0);
        let layout = view.layout(canvas).unwrap();
        let regions = layout.regions();
        for (hit, region) in &regions {
            let found = view.hit_test(canvas, centre(*region));
            match hit {
                TransportHit::RulerAt(_) => assert!(
                    matches!(found, TransportHit::RulerAt(_)),
                    "width {width}: ruler row gave {found:?}"
                ),
                other => assert_eq!(found, *other, "width {width}"),
            }
            assert!(
                inside(*region, layout.pill),
                "width {width}: {hit:?} leaves the pill"
            );
        }
        for (index, (first_hit, first)) in regions.iter().enumerate() {
            for (second_hit, second) in regions.iter().skip(index + 1) {
                assert!(
                    !overlaps(*first, *second),
                    "width {width}: {first_hit:?} overlaps {second_hit:?}"
                );
            }
        }
        let expected = 2 + 4 + 1 + usize::from(review) + usize::from(reduced_motion);
        assert_eq!(regions.len(), expected, "width {width}");
    }
}

#[test]
fn live_button_exists_only_in_review() {
    let live_mode = Fixture::new();
    assert!(live_mode.view().layout(canvas()).unwrap().live.is_none());
    let review = Fixture::review();
    assert!(review.view().layout(canvas()).unwrap().live.is_some());
    assert_eq!(review.state.mode, PreviewTransportMode::Review);
}

#[test]
fn chip_hit_exists_only_with_reduced_motion() {
    let mut fixture = Fixture::new();
    assert!(fixture.view().layout(canvas()).unwrap().chip.is_none());
    fixture.reduced_motion = true;
    let layout = fixture.view().layout(canvas()).unwrap();
    let chip = layout.chip.unwrap();
    assert_eq!(
        fixture.view().hit_test(canvas(), centre(chip)),
        TransportHit::Chip
    );
}

#[test]
fn speed_segments_follow_the_preset_order() {
    let fixture = Fixture::new();
    let layout = fixture.view().layout(canvas()).unwrap();
    let order: Vec<PlaybackSpeed> = layout.speeds.iter().map(|(speed, _)| *speed).collect();
    assert_eq!(order, PlaybackSpeed::PRESETS.to_vec());
    for pair in layout.speeds.windows(2) {
        assert!(pair[0].1.origin.x < pair[1].1.origin.x);
    }
    let (speed, region) = layout.speeds[3];
    assert_eq!(
        fixture.view().hit_test(canvas(), centre(region)),
        TransportHit::Speed(speed)
    );
}

#[test]
fn the_pill_stays_inside_a_small_canvas_even_in_the_worst_case() {
    let mut fixture = Fixture::review();
    fixture.reduced_motion = true;
    fixture.strips = (0..8).map(|index| strip("n", index * 100, 5000)).collect();
    fixture.strip_labels = vec!["n"; 8];
    for (width, height) in [
        (300.0, 700.0),
        (300.0, 260.0),
        (300.0, 200.0),
        (232.0, 240.0),
    ] {
        let canvas = canvas_of(width, height);
        let Some(layout) = fixture.view().layout(canvas) else {
            continue;
        };
        assert!(
            inside(layout.pill, canvas),
            "{width}x{height}: pill leaves the canvas"
        );
        assert!(
            layout.pill.origin.y + layout.pill.size.y
                <= canvas.origin.y + canvas.size.y - BOTTOM_MARGIN + 0.01,
            "{width}x{height}: pill is not above the bottom margin"
        );
        let mut cells = vec![
            layout.summary.name,
            layout.summary.lane,
            layout.ruler_row,
            layout.notice,
        ];
        cells.extend(
            layout
                .rows
                .iter()
                .flat_map(|row| [row.cells.name, row.cells.lane]),
        );
        for cell in cells {
            assert!(
                inside(cell, layout.pill),
                "{width}x{height}: a cell leaves the pill"
            );
        }
    }
    let layout = fixture.view().layout(canvas_of(300.0, 700.0)).unwrap();
    assert_eq!(layout.pill.size.x, 268.0);
}

#[test]
fn rows_are_dropped_when_the_canvas_is_short() {
    let mut fixture = Fixture::new();
    fixture.strips = (0..6).map(|index| strip("n", 0, 1000 + index)).collect();
    fixture.strip_labels = vec!["n"; 6];
    let tall = fixture.view().layout(canvas_of(1000.0, 700.0)).unwrap();
    assert_eq!(tall.rows.len(), MAX_VISIBLE_ROWS);
    let short = fixture.view().layout(canvas_of(1000.0, 150.0)).unwrap();
    assert!(short.rows.len() < MAX_VISIBLE_ROWS);
}

#[test]
fn node_rows_start_at_scroll_rows_and_the_scroll_is_clamped() {
    let mut fixture = Fixture::new();
    fixture.strips = (0..7)
        .map(|index| strip("n", 0, 100 * (index + 1)))
        .collect();
    fixture.strip_labels = vec!["n"; 7];
    fixture.scroll_rows = 2;
    let layout = fixture.view().layout(canvas()).unwrap();
    let indices: Vec<usize> = layout.rows.iter().map(|row| row.strip_index).collect();
    assert_eq!(indices, vec![2, 3, 4, 5]);

    fixture.scroll_rows = 99;
    let layout = fixture.view().layout(canvas()).unwrap();
    let indices: Vec<usize> = layout.rows.iter().map(|row| row.strip_index).collect();
    assert_eq!(indices, vec![3, 4, 5, 6]);
    assert_eq!(max_scroll_rows(7), 3);
    assert_eq!(max_scroll_rows(2), 0);

    fixture.strips.clear();
    let layout = fixture.view().layout(canvas()).unwrap();
    assert!(layout.rows.is_empty());
}

#[test]
fn strip_bars_are_scaled_to_the_ruler_and_a_zero_length_strip_is_a_tick() {
    let lane = rect(10.0, 0.0, 500.0, 14.0);
    let bar = strip_bar_rect(lane, &strip("a", 1000, 3000), 5000);
    assert!((bar.origin.x - 110.0).abs() < 0.01);
    assert!((bar.size.x - 200.0).abs() < 0.01);

    let tick = strip_bar_rect(lane, &strip("a", 2500, 2500), 5000);
    assert!((tick.origin.x - 260.0).abs() < 0.01);
    assert_eq!(tick.size.x, TICK_WIDTH);

    let tick_at_end = strip_bar_rect(lane, &strip("a", 5000, 5000), 5000);
    assert!(inside(tick_at_end, lane));
    assert_eq!(tick_at_end.size.x, TICK_WIDTH);
}

#[test]
fn ruler_x_clamps_to_the_ends_and_maps_nan_to_zero() {
    let track = rect(50.0, 0.0, 640.0, 20.0);
    assert_eq!(ruler_x_to_ms(-1000.0, track, RULER_MS), 0);
    assert_eq!(ruler_x_to_ms(50.0, track, RULER_MS), 0);
    assert_eq!(ruler_x_to_ms(370.0, track, RULER_MS), 2500);
    assert_eq!(ruler_x_to_ms(690.0, track, RULER_MS), RULER_MS);
    assert_eq!(ruler_x_to_ms(9000.0, track, RULER_MS), RULER_MS);
    assert_eq!(ruler_x_to_ms(f32::INFINITY, track, RULER_MS), RULER_MS);
    assert_eq!(ruler_x_to_ms(f32::NEG_INFINITY, track, RULER_MS), 0);
    assert_eq!(ruler_x_to_ms(f32::NAN, track, RULER_MS), 0);
    assert_eq!(ruler_x_to_ms(370.0, track, 0), 0);
    assert_eq!(
        ruler_x_to_ms(370.0, rect(50.0, 0.0, 0.0, 20.0), RULER_MS),
        0
    );
}

#[test]
fn ruler_x_and_ms_round_trip_within_one_millisecond() {
    let track = rect(50.0, 0.0, 640.0, 20.0);
    for ms in 0..=RULER_MS {
        let x = ms_to_ruler_x(ms, track, RULER_MS);
        assert!(x >= track.origin.x && x <= track.origin.x + track.size.x);
        let back = ruler_x_to_ms(x, track, RULER_MS);
        assert!(back.abs_diff(ms) <= 1, "{ms} ms came back as {back} ms");
    }
    assert_eq!(ms_to_ruler_x(9999, track, RULER_MS), 690.0);
    assert_eq!(ms_to_ruler_x(10, track, 0), 50.0);
}

#[test]
fn a_ruler_hit_carries_the_time_under_the_pointer_and_drag_tracks_outside_the_row() {
    let fixture = Fixture::new();
    let view = fixture.view();
    let layout = view.layout(canvas()).unwrap();
    let y = layout.ruler_row.origin.y + 5.0;
    let middle = layout.track.origin.x + layout.track.size.x / 2.0;
    assert_eq!(
        view.hit_test(canvas(), Point2D::new(middle, y)),
        TransportHit::RulerAt(2500)
    );
    let overhang = layout.ruler_row.origin.x + 1.0;
    assert_eq!(
        view.hit_test(canvas(), Point2D::new(overhang, y)),
        TransportHit::RulerAt(0)
    );
    assert_eq!(view.ruler_ms_at(canvas(), middle), Some(2500));
    assert_eq!(view.ruler_ms_at(canvas(), 1.0e9), Some(RULER_MS));
    assert_eq!(
        view.hit_test(canvas(), Point2D::new(0.0, 0.0)),
        TransportHit::None
    );
    let strip_row_y = layout.summary.lane.origin.y + 2.0;
    assert_eq!(
        view.hit_test(canvas(), Point2D::new(middle, strip_row_y)),
        TransportHit::None
    );
}

#[test]
fn keys_map_to_the_transport_actions() {
    let named = KeyValue::Named;
    let table = [
        (
            named(NamedKey::Space),
            false,
            Some(TransportKeyAction::TogglePlay),
        ),
        (
            KeyValue::Char(' '),
            false,
            Some(TransportKeyAction::TogglePlay),
        ),
        (
            named(NamedKey::ArrowLeft),
            false,
            Some(TransportKeyAction::StepBy(-100)),
        ),
        (
            named(NamedKey::ArrowRight),
            false,
            Some(TransportKeyAction::StepBy(100)),
        ),
        (
            named(NamedKey::ArrowLeft),
            true,
            Some(TransportKeyAction::StepBy(-1000)),
        ),
        (
            named(NamedKey::ArrowRight),
            true,
            Some(TransportKeyAction::StepBy(1000)),
        ),
        (
            named(NamedKey::PageUp),
            false,
            Some(TransportKeyAction::StepBy(1000)),
        ),
        (
            named(NamedKey::PageDown),
            false,
            Some(TransportKeyAction::StepBy(-1000)),
        ),
        (
            named(NamedKey::PageUp),
            true,
            Some(TransportKeyAction::StepBy(1000)),
        ),
        (
            named(NamedKey::Home),
            false,
            Some(TransportKeyAction::JumpToStart),
        ),
        (
            named(NamedKey::End),
            false,
            Some(TransportKeyAction::JumpToEnd),
        ),
        (named(NamedKey::Escape), false, None),
        (named(NamedKey::ArrowUp), false, None),
        (named(NamedKey::ArrowDown), false, None),
        (named(NamedKey::Enter), false, None),
        (KeyValue::Char('a'), false, None),
        (KeyValue::Unidentified("Dead".to_owned()), false, None),
    ];
    for (key, shift, expected) in table {
        assert_eq!(
            key_to_action(&key, shift),
            expected,
            "{key:?} shift {shift}"
        );
    }
}

#[test]
fn time_and_speed_texts_have_a_fixed_format() {
    assert_eq!(format_time(0), "0.000 s");
    assert_eq!(format_time(1200), "1.200 s");
    assert_eq!(format_time(61_005), "61.005 s");
    let labels: Vec<&str> = PlaybackSpeed::PRESETS.map(speed_label).to_vec();
    assert_eq!(labels, vec!["1x", "0.5x", "0.25x", "0.1x"]);
}

#[test]
fn label_for_names_the_play_button_by_its_next_action() {
    let mut fixture = Fixture::new();
    assert_eq!(
        fixture.view().label_for(TransportHit::PlayPause),
        Some("Pause")
    );
    fixture.state.pause();
    let view = fixture.view();
    assert_eq!(view.label_for(TransportHit::PlayPause), Some("Play"));
    assert_eq!(view.label_for(TransportHit::Restart), Some("Restart"));
    assert_eq!(view.label_for(TransportHit::Live), Some("Live"));
    assert_eq!(view.label_for(TransportHit::Chip), Some("Reduce motion"));
    assert_eq!(
        view.label_for(TransportHit::Speed(PlaybackSpeed::Half)),
        None
    );
    assert_eq!(view.label_for(TransportHit::None), None);
}
