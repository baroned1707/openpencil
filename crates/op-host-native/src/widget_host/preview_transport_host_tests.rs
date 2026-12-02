//! Host wiring of the Preview transport bar: Live -> Review, the per-frame
//! clock, rebuild coalescing, failure and teardown, all without a window.

use super::{PreviewTransportMode, TransportCommand};
use crate::widget_host::WidgetHostNative;
use op_editor_core::editor_ui_state::PlaybackSpeed;
use op_editor_core::EditorState;

const VIEWPORT: (f32, f32) = (1000.0, 700.0);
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
                }}]
            }}]
        }}"##
    ))
    .expect("transport fixture parses")
    .value
}

/// A host in Live Preview whose lifecycle has begun, with the late host clock.
pub(super) fn live_host(animated: bool) -> WidgetHostNative {
    let mut host = WidgetHostNative::new();
    host.install_imported_state(EditorState::from_document(document(animated)));
    host.last_viewport_w = VIEWPORT.0;
    host.last_viewport_h = VIEWPORT.1;
    host.set_now_ms(LATE_CLOCK_MS);
    assert!(host.enter_preview(VIEWPORT));
    // Past the canvas <-> device-frame merge, so the lifecycle has begun.
    host.set_now_ms(LATE_CLOCK_MS + 300);
    let _ = host.pump_preview();
    host.settle_mode_transition();
    host
}

/// One frame of `ms` host time.
pub(super) fn frame(host: &mut WidgetHostNative, ms: u64) {
    host.set_now_ms(host.now_ms() + ms);
    let _ = host.pump_preview();
}

fn state(host: &WidgetHostNative) -> &op_editor_core::editor_ui_state::PreviewTransportState {
    &host.editor_state.editor_ui.preview_transport
}

fn live_elapsed(host: &WidgetHostNative) -> u64 {
    host.preview
        .as_ref()
        .expect("live session")
        .lifecycle_elapsed_ms()
}

fn review_opacity(host: &WidgetHostNative) -> f32 {
    host.preview_transport
        .review
        .as_ref()
        .expect("review session")
        .sampled_scene()
        .active_page()
        .and_then(|page| page.find("hero"))
        .map(|hero| hero.opacity)
        .expect("hero node")
}

#[test]
fn the_ruler_comes_from_the_projection_and_a_static_document_hides_the_bar() {
    let mut host = live_host(true);
    host.transport_sync_strips();
    assert_eq!(state(&host).ruler_ms, 1000);
    assert_eq!(host.preview_transport.strip_names, vec!["Hero".to_owned()]);
    assert!(host.transport_visible());

    let mut still = live_host(false);
    still.transport_apply(TransportCommand::PlayPause);
    assert_eq!(state(&still).ruler_ms, 0);
    assert!(!still.transport_visible());
    assert_eq!(state(&still).mode, PreviewTransportMode::Live);
    assert!(still.preview_transport.review.is_none());
}

#[test]
fn pausing_from_live_writes_the_live_clock_into_the_playhead() {
    let mut host = live_host(true);
    frame(&mut host, 300);
    let live_ms = live_elapsed(&host);
    assert!((300..1000).contains(&live_ms), "live clock {live_ms}");

    host.transport_apply(TransportCommand::PlayPause);
    assert_eq!(state(&host).mode, PreviewTransportMode::Review);
    assert!(!state(&host).playing);
    assert_eq!(state(&host).playhead_ms, live_ms);

    frame(&mut host, 16);
    let expected = live_ms as f32 / 1000.0;
    assert!((review_opacity(&host) - expected).abs() < 0.01);
    assert_eq!(host.preview_transport.builds, 1);
}

#[test]
fn a_speed_change_in_live_keeps_the_position_and_keeps_playing() {
    let mut host = live_host(true);
    frame(&mut host, 200);
    let live_ms = live_elapsed(&host);
    host.transport_apply(TransportCommand::Speed(PlaybackSpeed::Quarter));
    assert_eq!(state(&host).mode, PreviewTransportMode::Review);
    assert!(state(&host).playing);
    assert_eq!(state(&host).playhead_ms, live_ms);

    frame(&mut host, 100);
    assert_eq!(state(&host).playhead_ms, live_ms + 25);
}

#[test]
fn forward_playback_pumps_the_review_session_at_a_late_host_clock() {
    let mut host = live_host(true);
    host.transport_apply(TransportCommand::SeekTo(100));
    frame(&mut host, 16);
    assert_eq!(host.preview_transport.builds, 1);
    let first = review_opacity(&host);
    assert!((first - 0.116).abs() < 0.01);

    for _ in 0..10 {
        frame(&mut host, 16);
    }
    assert_eq!(state(&host).playhead_ms, 276);
    assert!((review_opacity(&host) - 0.276).abs() < 0.01, "frame moved");
    assert_eq!(host.preview_transport.builds, 1, "forward never rebuilds");
}

#[test]
fn playback_stops_at_the_end_of_the_ruler() {
    let mut host = live_host(true);
    host.transport_apply(TransportCommand::SeekTo(900));
    for _ in 0..4 {
        frame(&mut host, 100);
    }
    assert_eq!(state(&host).playhead_ms, 1000);
    assert!(!state(&host).playing);
    assert!((review_opacity(&host) - 1.0).abs() < 0.001);
}

#[test]
fn a_stalled_frame_cannot_make_review_jump() {
    let mut host = live_host(true);
    host.transport_apply(TransportCommand::SeekTo(100));
    frame(&mut host, 5_000);
    assert_eq!(state(&host).playhead_ms, 100 + super::MAX_TICK_MS);
}

#[test]
fn backward_seeks_rebuild_once_per_frame_and_the_latest_position_wins() {
    let mut host = live_host(true);
    host.transport_apply(TransportCommand::SeekTo(500));
    frame(&mut host, 0);
    assert_eq!(host.preview_transport.builds, 1);
    host.transport_apply(TransportCommand::PlayPause);

    for target in [400, 100, 300] {
        host.transport_apply(TransportCommand::SeekTo(target));
    }
    frame(&mut host, 16);
    assert_eq!(
        host.preview_transport.builds, 2,
        "one rebuild for three seeks"
    );
    assert!((review_opacity(&host) - 0.3).abs() < 0.01, "latest wins");

    host.transport_apply(TransportCommand::SeekTo(400));
    frame(&mut host, 16);
    assert_eq!(
        host.preview_transport.builds, 2,
        "forward advances in place"
    );
    assert!((review_opacity(&host) - 0.4).abs() < 0.01);
}

#[test]
fn a_failed_build_stays_in_live_with_a_notice() {
    let mut host = live_host(true);
    frame(&mut host, 200);
    host.transport_apply(TransportCommand::PlayPause);
    let rebuilt = host.transport_sync_review_with(|_, _| {
        Err(crate::preview::PreviewEnterError::BuildRuntime(
            "injected".into(),
        ))
    });
    assert!(rebuilt);
    assert_eq!(state(&host).mode, PreviewTransportMode::Live);
    assert!(state(&host).playing);
    assert!(host.preview_transport.review.is_none());
    assert!(host.preview_transport.build_failed);
    assert!(host.preview_paint_session().is_some(), "Live still paints");

    host.transport_apply(TransportCommand::SeekTo(100));
    assert!(
        !host.preview_transport.build_failed,
        "next command clears it"
    );
}

#[test]
fn live_drops_the_review_session_and_restarts_the_live_one() {
    let mut host = live_host(true);
    frame(&mut host, 400);
    host.transport_apply(TransportCommand::SeekTo(800));
    frame(&mut host, 16);
    assert!(host.preview_transport.review.is_some());

    host.transport_apply(TransportCommand::Live);
    assert!(host.preview_transport.review.is_none());
    assert_eq!(state(&host).mode, PreviewTransportMode::Live);
    assert_eq!(state(&host).playhead_ms, 0);
    assert_eq!(live_elapsed(&host), 0, "a fresh Live entry");
    assert!(!host.transport_in_review());
}

#[test]
fn restart_in_live_restarts_the_live_session_without_entering_review() {
    let mut host = live_host(true);
    frame(&mut host, 400);
    host.transport_apply(TransportCommand::Restart);
    assert_eq!(live_elapsed(&host), 0);
    assert_eq!(state(&host).mode, PreviewTransportMode::Live);
    assert!(host.preview_transport.review.is_none());
}

#[test]
fn review_never_drives_the_live_session() {
    let mut host = live_host(true);
    frame(&mut host, 100);
    host.transport_apply(TransportCommand::SeekTo(900));
    let live_before = live_elapsed(&host);
    for _ in 0..3 {
        frame(&mut host, 16);
    }
    assert_eq!(
        live_elapsed(&host),
        live_before + 48,
        "only the host clock moves Live"
    );
}

#[test]
fn exiting_preview_clears_the_review_session() {
    let mut host = live_host(true);
    host.transport_apply(TransportCommand::SeekTo(500));
    frame(&mut host, 16);
    assert!(host.preview_transport.review.is_some());

    host.exit_preview();
    assert!(host.preview_transport.review.is_none());
    assert_eq!(state(&host).mode, PreviewTransportMode::Live);
    assert_eq!(state(&host).ruler_ms, 0);
}

#[test]
fn the_host_wakes_while_review_moves_and_rests_when_paused_and_caught_up() {
    let mut host = live_host(true);
    assert_eq!(
        host.transport_wake_deadline_ms(),
        None,
        "Live owns its own deadlines"
    );

    host.transport_apply(TransportCommand::SeekTo(100));
    assert_eq!(
        host.transport_wake_deadline_ms(),
        Some(host.now_ms() + super::FRAME_MS),
        "not built yet"
    );
    frame(&mut host, 16);
    assert!(host.next_animation_deadline_ms().is_some(), "playing");

    host.transport_apply(TransportCommand::PlayPause);
    frame(&mut host, 16);
    assert_eq!(host.transport_wake_deadline_ms(), None);
}

fn image_document(src: &str) -> jian_ops_schema::PenDocument {
    serde_json::from_value(serde_json::json!({"version":"1.1","children":[{
        "type":"frame","id":"screen","width":375,"height":812,"children":[{
            "type":"image","id":"photo","x":20,"y":20,"width":120,"height":120,"src":src,
            "opacity":1,
            "animations":[{"trigger":"mount","durationMs":500,"easing":"linear","keyframes":[
                {"offset":0,"values":{"opacity":0}},{"offset":1,"values":{"opacity":1}}]}]
        }]
    }]}))
    .expect("image fixture")
}

fn review_image_src(host: &WidgetHostNative) -> Option<String> {
    host.preview_transport
        .review
        .as_ref()
        .expect("review session")
        .sampled_scene()
        .active_page()
        .and_then(|page| page.find("photo"))
        .and_then(|photo| photo.image_src.as_deref().map(str::to_owned))
}

#[test]
fn an_image_accepted_during_review_reaches_the_review_session() {
    let mut host = WidgetHostNative::new();
    host.install_imported_state(EditorState::from_document(image_document(
        "placeholder://image-search-failed",
    )));
    host.last_viewport_w = VIEWPORT.0;
    host.last_viewport_h = VIEWPORT.1;
    assert!(host.enter_preview(VIEWPORT));
    host.refresh_layout_scene();
    frame(&mut host, 300);
    host.transport_apply(TransportCommand::SeekTo(200));
    frame(&mut host, 16);
    assert_eq!(
        review_image_src(&host).as_deref(),
        Some("placeholder://image-search-failed")
    );

    // The background enrichment completes: in-place mutation, no new preview.
    let accepted = "op-image:accepted-photo";
    host.editor_state.doc = image_document(accepted);
    host.editor_state.mark_document_changed();
    host.mark_editor_state_dirty();
    host.refresh_layout_scene();
    assert_eq!(review_image_src(&host).as_deref(), Some(accepted));
    assert_eq!(
        host.preview_transport.builds, 1,
        "synced in place, not rebuilt"
    );

    // A review rebuilt later (backward seek) reads the same source.
    host.transport_apply(TransportCommand::SeekTo(50));
    frame(&mut host, 0);
    assert_eq!(host.preview_transport.builds, 2);
    assert_eq!(review_image_src(&host).as_deref(), Some(accepted));
}
