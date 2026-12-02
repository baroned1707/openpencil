//! Controller tests without a window: a `PreviewSession`, the editor state and
//! a fake host clock are all it needs.

use super::*;
use op_editor_core::editor_ui_state::preview_transport_input::TransportHit;
use op_editor_core::editor_ui_state::PlaybackSpeed;
use op_editor_ui::Rect;

/// A late host clock: a review session that read it would freeze.
const LATE_CLOCK_MS: u64 = 600_000;

fn document(animated: bool) -> jian_ops_schema::PenDocument {
    let animation = if animated {
        r##","animations":[{"trigger":"mount","keyframes":[
            {"offset":0,"values":{"opacity":0}},
            {"offset":1,"values":{"opacity":1}}
        ],"durationMs":1000,"easing":"linear"}]"##
    } else {
        ""
    };
    jian_ops_schema::load_str(&format!(
        r##"{{
            "version":"1.1","formatVersion":"1.1","id":"transport",
            "app":{{"name":"transport","version":"1","id":"transport"}},
            "children":[{{
                "type":"frame","id":"screen","x":0,"y":0,"width":390,"height":844,
                "fill":[{{"type":"solid","color":"#ffffff"}}],
                "children":[{{
                    "type":"rectangle","id":"hero","name":"Hero","x":16,"y":24,
                    "width":358,"height":180,"opacity":1,
                    "fill":[{{"type":"solid","color":"#111111"}}]{animation}
                }},{{
                    "type":"switch","id":"toggle","x":32,"y":300,
                    "width":44,"height":24
                }}]
            }}]
        }}"##
    ))
    .expect("transport fixture parses")
    .value
}

/// An editor, a Live session whose lifecycle has begun, and the controller,
/// driven the way a host frame loop drives them.
struct Harness {
    editor: EditorState,
    live: PreviewSession,
    controller: PreviewTransportController,
    now_ms: u64,
}

impl Harness {
    fn new(animated: bool) -> Self {
        let editor = EditorState::from_document(document(animated));
        let mut live = PreviewSession::enter(
            &editor.doc,
            (1000.0, 700.0),
            &Default::default(),
            0,
            false,
            false,
            jian_core::layout::measure::default_backend(),
            LATE_CLOCK_MS,
        )
        .expect("live session");
        let now_ms = LATE_CLOCK_MS + 300;
        live.set_now_ms(now_ms);
        live.begin_lifecycle(now_ms);
        let mut harness = Self {
            editor,
            live,
            controller: PreviewTransportController::default(),
            now_ms,
        };
        harness.frame(0);
        harness
    }

    /// Run `use_controller` with the controller and what it borrows.
    fn with<R>(
        &mut self,
        use_controller: impl FnOnce(&mut PreviewTransportController, TransportEnv<'_>) -> R,
    ) -> R {
        let env = TransportEnv {
            editor: &mut self.editor,
            live: Some(&mut self.live),
            now_ms: self.now_ms,
            slideshow_active: false,
        };
        use_controller(&mut self.controller, env)
    }

    /// One frame of `ms` host time: the host pumps Live, then ticks the bar.
    fn frame(&mut self, ms: u64) -> TransportOutcome {
        self.now_ms += ms;
        self.live.pump(self.now_ms);
        let now_ms = self.now_ms;
        let (controller, env) = (
            &mut self.controller,
            TransportEnv {
                editor: &mut self.editor,
                live: Some(&mut self.live),
                now_ms,
                slideshow_active: false,
            },
        );
        controller.tick(env)
    }

    fn apply(&mut self, command: TransportCommand) -> TransportOutcome {
        let Self {
            editor,
            live,
            controller,
            now_ms,
        } = self;
        controller.apply(
            TransportEnv {
                editor,
                live: Some(live),
                now_ms: *now_ms,
                slideshow_active: false,
            },
            command,
        )
    }

    fn state(&self) -> &PreviewTransportState {
        &self.editor.editor_ui.preview_transport
    }

    fn live_elapsed(&self) -> u64 {
        self.live.lifecycle_elapsed_ms()
    }

    fn review_opacity(&self) -> f32 {
        self.controller
            .review()
            .expect("review session")
            .sampled_scene()
            .active_page()
            .and_then(|page| page.find("hero"))
            .map(|hero| hero.opacity)
            .expect("hero node")
    }

    fn visible(&self) -> bool {
        PreviewTransportController::visible(&self.editor, true, false)
    }
}

#[test]
fn the_ruler_comes_from_the_projection_and_a_static_document_hides_the_bar() {
    let mut harness = Harness::new(true);
    harness.apply(TransportCommand::SeekTo(0));
    assert_eq!(harness.state().ruler_ms, 1000);
    assert_eq!(harness.controller.strip_names(), ["Hero".to_owned()]);
    assert!(harness.visible());

    let mut still = Harness::new(false);
    still.apply(TransportCommand::PlayPause);
    assert_eq!(still.state().ruler_ms, 0);
    assert!(!still.visible());
    assert_eq!(still.state().mode, PreviewTransportMode::Live);
    assert!(still.controller.review().is_none());
}

#[test]
fn pausing_from_live_writes_the_live_clock_into_the_playhead() {
    let mut harness = Harness::new(true);
    harness.frame(300);
    let live_ms = harness.live_elapsed();
    assert!((300..1000).contains(&live_ms), "live clock {live_ms}");

    harness.apply(TransportCommand::PlayPause);
    assert_eq!(harness.state().mode, PreviewTransportMode::Review);
    assert!(!harness.state().playing);
    assert_eq!(harness.state().playhead_ms, live_ms);

    harness.frame(16);
    let expected = live_ms as f32 / 1000.0;
    assert!((harness.review_opacity() - expected).abs() < 0.01);
    assert_eq!(harness.controller.builds(), 1);
}

#[test]
fn a_speed_change_in_live_keeps_the_position_and_keeps_playing() {
    let mut harness = Harness::new(true);
    harness.frame(200);
    let live_ms = harness.live_elapsed();
    harness.apply(TransportCommand::Speed(PlaybackSpeed::Quarter));
    assert_eq!(harness.state().mode, PreviewTransportMode::Review);
    assert!(harness.state().playing);
    assert_eq!(harness.state().playhead_ms, live_ms);

    harness.frame(100);
    assert_eq!(harness.state().playhead_ms, live_ms + 25);
}

#[test]
fn forward_playback_pumps_the_review_session_at_a_late_host_clock() {
    let mut harness = Harness::new(true);
    harness.apply(TransportCommand::SeekTo(100));
    harness.frame(16);
    assert_eq!(harness.controller.builds(), 1);
    let first = harness.review_opacity();
    assert!((first - 0.116).abs() < 0.01);

    for _ in 0..10 {
        harness.frame(16);
    }
    assert_eq!(harness.state().playhead_ms, 276);
    assert!(
        (harness.review_opacity() - 0.276).abs() < 0.01,
        "frame moved"
    );
    assert_eq!(harness.controller.builds(), 1, "forward never rebuilds");
}

#[test]
fn playback_stops_at_the_end_of_the_ruler() {
    let mut harness = Harness::new(true);
    harness.apply(TransportCommand::SeekTo(900));
    for _ in 0..4 {
        harness.frame(100);
    }
    assert_eq!(harness.state().playhead_ms, 1000);
    assert!(!harness.state().playing);
    assert!((harness.review_opacity() - 1.0).abs() < 0.001);
}

#[test]
fn a_stalled_frame_cannot_make_review_jump() {
    let mut harness = Harness::new(true);
    harness.apply(TransportCommand::SeekTo(100));
    harness.frame(5_000);
    assert_eq!(harness.state().playhead_ms, 100 + MAX_TICK_MS);
}

#[test]
fn backward_seeks_rebuild_once_per_frame_and_the_latest_position_wins() {
    let mut harness = Harness::new(true);
    harness.apply(TransportCommand::SeekTo(500));
    harness.frame(0);
    assert_eq!(harness.controller.builds(), 1);
    harness.apply(TransportCommand::PlayPause);

    for target in [400, 100, 300] {
        harness.apply(TransportCommand::SeekTo(target));
    }
    harness.frame(16);
    assert_eq!(
        harness.controller.builds(),
        2,
        "one rebuild for three seeks"
    );
    assert!((harness.review_opacity() - 0.3).abs() < 0.01, "latest wins");

    harness.apply(TransportCommand::SeekTo(400));
    harness.frame(16);
    assert_eq!(harness.controller.builds(), 2, "forward advances in place");
    assert!((harness.review_opacity() - 0.4).abs() < 0.01);
}

#[test]
fn a_failed_build_stays_in_live_with_a_notice() {
    let mut harness = Harness::new(true);
    harness.frame(200);
    harness.apply(TransportCommand::PlayPause);
    let outcome = {
        let Harness {
            editor,
            live,
            controller,
            now_ms,
        } = &mut harness;
        controller.sync_review_with(
            TransportEnv {
                editor,
                live: Some(live),
                now_ms: *now_ms,
                slideshow_active: false,
            },
            |_, _| {
                Err(op_preview_core::PreviewEnterError::BuildRuntime(
                    "injected".into(),
                ))
            },
        )
    };
    assert!(outcome.changed);
    assert_eq!(harness.state().mode, PreviewTransportMode::Live);
    assert!(harness.state().playing);
    assert!(harness.controller.review().is_none());
    assert!(harness.controller.build_failed());
    let paint = harness
        .controller
        .paint_session(&harness.editor, Some(&harness.live));
    assert!(paint.is_some(), "Live still paints");

    harness.apply(TransportCommand::SeekTo(100));
    assert!(!harness.controller.build_failed(), "next command clears it");
}

#[test]
fn live_drops_the_review_session_and_restarts_the_live_one() {
    let mut harness = Harness::new(true);
    harness.frame(400);
    harness.apply(TransportCommand::SeekTo(800));
    harness.frame(16);
    assert!(harness.controller.review().is_some());

    let outcome = harness.apply(TransportCommand::Live);
    assert!(
        outcome.live_restarted,
        "the host drops its pointer bookkeeping"
    );
    assert!(harness.controller.review().is_none());
    assert_eq!(harness.state().mode, PreviewTransportMode::Live);
    assert_eq!(harness.state().playhead_ms, 0);
    assert_eq!(harness.live_elapsed(), 0, "a fresh Live entry");
    assert!(!PreviewTransportController::in_review(&harness.editor));
}

#[test]
fn restart_in_live_restarts_the_live_session_without_entering_review() {
    let mut harness = Harness::new(true);
    harness.frame(400);
    let outcome = harness.apply(TransportCommand::Restart);
    assert!(outcome.live_restarted);
    assert_eq!(harness.live_elapsed(), 0);
    assert_eq!(harness.state().mode, PreviewTransportMode::Live);
    assert!(harness.controller.review().is_none());
}

#[test]
fn review_never_drives_the_live_session() {
    let mut harness = Harness::new(true);
    harness.frame(100);
    harness.apply(TransportCommand::SeekTo(900));
    let live_before = harness.live_elapsed();
    for _ in 0..3 {
        harness.frame(16);
    }
    assert_eq!(
        harness.live_elapsed(),
        live_before + 48,
        "only the host clock moves Live"
    );
}

#[test]
fn clearing_drops_the_review_session_and_the_state() {
    let mut harness = Harness::new(true);
    harness.apply(TransportCommand::SeekTo(500));
    harness.frame(16);
    assert!(harness.controller.review().is_some());

    harness.controller.clear(&mut harness.editor);
    assert!(harness.controller.review().is_none());
    assert_eq!(harness.state().mode, PreviewTransportMode::Live);
    assert_eq!(harness.state().ruler_ms, 0);
}

#[test]
fn the_host_wakes_while_review_moves_and_rests_when_paused_and_caught_up() {
    let mut harness = Harness::new(true);
    let wake = |harness: &Harness| {
        harness
            .controller
            .wake_deadline_ms(&harness.editor, true, harness.now_ms)
    };
    assert_eq!(wake(&harness), None, "Live owns its own deadlines");

    harness.apply(TransportCommand::SeekTo(100));
    assert_eq!(
        wake(&harness),
        Some(harness.now_ms + FRAME_MS),
        "not built yet"
    );
    harness.frame(16);
    assert!(wake(&harness).is_some(), "playing");

    harness.apply(TransportCommand::PlayPause);
    harness.frame(16);
    assert_eq!(wake(&harness), None);
}

#[test]
fn without_a_live_session_the_bar_does_nothing() {
    let mut harness = Harness::new(true);
    harness.frame(16);
    let outcome = harness.controller.apply(
        TransportEnv {
            editor: &mut harness.editor,
            live: None,
            now_ms: harness.now_ms,
            slideshow_active: false,
        },
        TransportCommand::PlayPause,
    );
    assert_eq!(outcome, TransportOutcome::default());
    assert_eq!(harness.state().mode, PreviewTransportMode::Live);
}

fn pill(hit: TransportHit) -> Option<BarPoint> {
    Some(BarPoint { in_pill: true, hit })
}

#[test]
fn a_button_acts_on_release_over_the_pressed_button() {
    let mut harness = Harness::new(true);
    harness.apply(TransportCommand::SeekTo(0));
    harness.controller.blur();

    let press =
        harness.with(|controller, env| controller.press(env, pill(TransportHit::PlayPause)));
    assert!(press.consumed && press.dirty);
    assert_eq!(
        harness.state().mode,
        PreviewTransportMode::Review,
        "only the seek so far"
    );
    harness
        .controller
        .hover(Some(&mut harness.live), pill(TransportHit::PlayPause));
    assert!(harness.state().playing, "press alone does not toggle");

    let release = harness.with(|controller, env| controller.release(env));
    assert!(release.consumed);
    assert!(
        !harness.state().playing,
        "release over the same button toggled it"
    );
}

#[test]
fn a_release_away_from_the_pressed_button_does_nothing() {
    let mut harness = Harness::new(true);
    harness.apply(TransportCommand::SeekTo(0));
    assert!(harness.state().playing);

    harness.with(|controller, env| controller.press(env, pill(TransportHit::PlayPause)));
    harness
        .controller
        .hover(Some(&mut harness.live), pill(TransportHit::Restart));
    harness.with(|controller, env| controller.release(env));
    assert!(harness.state().playing);
}

#[test]
fn a_press_outside_the_pill_is_not_the_bars_and_drops_its_focus() {
    let mut harness = Harness::new(true);
    harness.with(|controller, env| controller.press(env, pill(TransportHit::Chip)));
    assert!(harness.controller.has_focus(&harness.editor, true, false));

    let outside = Some(BarPoint {
        in_pill: false,
        hit: TransportHit::None,
    });
    let press = harness.with(|controller, env| controller.press(env, outside));
    assert!(!press.consumed);
    assert!(!harness.controller.has_focus(&harness.editor, true, false));
}

#[test]
fn the_ruler_seeks_on_press_and_follows_the_drag_until_release() {
    let mut harness = Harness::new(true);
    harness.with(|controller, env| controller.press(env, pill(TransportHit::RulerAt(250))));
    assert!(PreviewTransportController::is_dragging(&harness.editor));
    assert_eq!(harness.state().playhead_ms, 250);

    let moved = harness.with(|controller, env| controller.drag_move(env, Some(700)));
    assert!(moved.consumed);
    assert_eq!(harness.state().playhead_ms, 700);

    let off_ruler = harness.with(|controller, env| controller.drag_move(env, None));
    assert!(
        off_ruler.consumed,
        "a drag keeps the move even off the ruler"
    );
    assert_eq!(harness.state().playhead_ms, 700);

    harness.with(|controller, env| controller.release(env));
    assert!(!PreviewTransportController::is_dragging(&harness.editor));
}

#[test]
fn keys_act_only_while_the_bar_has_focus() {
    let mut harness = Harness::new(true);
    harness.frame(100);
    let ignored = harness.with(|controller, env| controller.key(env, " ", false));
    assert!(!ignored.consumed, "an unfocused bar takes no key");
    assert_eq!(harness.state().mode, PreviewTransportMode::Live);

    harness.with(|controller, env| controller.press(env, pill(TransportHit::Chip)));
    harness.with(|controller, env| controller.release(env));
    let space = harness.with(|controller, env| controller.key(env, " ", false));
    assert!(space.consumed);
    assert_eq!(harness.state().mode, PreviewTransportMode::Review);
    assert!(!harness.state().playing);

    let right = harness.with(|controller, env| controller.key(env, "ArrowRight", false));
    assert!(right.consumed);
    let before = harness.state().playhead_ms;
    harness.with(|controller, env| controller.key(env, "End", false));
    assert_eq!(harness.state().playhead_ms, 1000);
    harness.with(|controller, env| controller.key(env, "Home", false));
    assert_eq!(harness.state().playhead_ms, 0);
    assert!(before > 0);

    let escape = harness.with(|controller, env| controller.key(env, "Escape", false));
    assert!(!escape.consumed, "Escape is not a bar key");
    let other = harness.with(|controller, env| controller.key(env, "a", false));
    assert!(!other.consumed);
}

#[test]
fn hover_over_the_pill_is_the_bars_and_changes_only_when_the_region_changes() {
    let mut harness = Harness::new(true);
    let first = harness
        .controller
        .hover(Some(&mut harness.live), pill(TransportHit::Restart));
    assert!(first.consumed && first.dirty);
    let same = harness
        .controller
        .hover(Some(&mut harness.live), pill(TransportHit::Restart));
    assert!(same.consumed && !same.dirty);
    let left = harness.controller.hover(Some(&mut harness.live), None);
    assert!(!left.consumed && left.dirty);
}

#[test]
fn the_wheel_over_the_pill_scrolls_the_rows_within_bounds() {
    let mut harness = Harness::new(true);
    harness.apply(TransportCommand::SeekTo(0));
    assert!(!harness.controller.scroll(false, 1.0).consumed);
    let down = harness.controller.scroll(true, 1.0);
    assert!(down.consumed);
    assert!(!down.dirty, "one strip has no rows to scroll to");
}

#[test]
fn entering_the_bar_clears_the_hover_the_content_had() {
    use jian_core::gesture::pointer::{PointerKind, PointerPhase};
    let mut harness = Harness::new(true);
    harness.live.dispatch_pointer_for_id_at(
        1,
        PointerKind::Mouse,
        40.0,
        310.0,
        PointerPhase::Hover,
        harness.now_ms,
    );
    assert_eq!(
        harness.live.interaction().hovered_node(),
        Some("toggle"),
        "control: the content is hovered"
    );

    let outcome = harness
        .controller
        .hover(Some(&mut harness.live), pill(TransportHit::PlayPause));
    assert!(outcome.consumed && outcome.dirty);
    assert_eq!(harness.live.interaction().hovered_node(), None);

    // Off the bar the content keeps whatever hover it has.
    harness.live.dispatch_pointer_for_id_at(
        1,
        PointerKind::Mouse,
        40.0,
        310.0,
        PointerPhase::Hover,
        harness.now_ms,
    );
    harness.controller.hover(Some(&mut harness.live), None);
    assert_eq!(harness.live.interaction().hovered_node(), Some("toggle"));
}

#[test]
fn the_bar_stage_ends_where_the_status_bar_begins() {
    let canvas = Rect::xywh(252.0, 48.0, 748.0, 652.0);
    let status_bar = Rect::xywh(850.0, 650.0, 134.0, 34.0);
    let stage = bar_stage(canvas, Some(status_bar));
    assert_eq!(stage.origin, canvas.origin);
    assert_eq!(stage.size.x, canvas.size.x);
    assert_eq!(stage.origin.y + stage.size.y, status_bar.origin.y);

    assert_eq!(bar_stage(canvas, None), canvas, "no StatusBar, no change");
    let above = Rect::xywh(850.0, 0.0, 134.0, 34.0);
    assert_eq!(bar_stage(canvas, Some(above)).size.y, 0.0, "never negative");
}
