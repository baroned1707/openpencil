//! Host wiring of the Preview transport bar: Live -> Review, the per-frame
//! clock, rebuild coalescing, failure and teardown, all without a window.

use crate::widget_host::WidgetHostNative;
use op_editor_core::editor_ui_state::PreviewTransportMode;
use op_editor_core::EditorState;
use op_editor_host_core::preview_transport::{TransportCommand, FRAME_MS};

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

/// A host in Live Preview whose lifecycle has begun, with the late host clock.
pub(super) fn live_host(animated: bool) -> WidgetHostNative {
    live_host_with(document(animated))
}

/// Like [`live_host`], for a given document.
pub(super) fn live_host_with(document: jian_ops_schema::PenDocument) -> WidgetHostNative {
    let mut host = WidgetHostNative::new();
    host.install_imported_state(EditorState::from_document(document));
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

#[test]
fn exiting_preview_clears_the_review_session() {
    let mut host = live_host(true);
    host.transport_apply(TransportCommand::SeekTo(500));
    frame(&mut host, 16);
    assert!(host.preview_transport.review().is_some());

    host.exit_preview();
    assert!(host.preview_transport.review().is_none());
    assert_eq!(state(&host).mode, PreviewTransportMode::Live);
    assert_eq!(state(&host).ruler_ms, 0);
}

#[test]
fn the_host_folds_the_bars_wake_into_its_own_deadline() {
    let mut host = live_host(true);
    host.transport_apply(TransportCommand::SeekTo(100));
    frame(&mut host, 16);
    assert!(host.next_animation_deadline_ms().is_some(), "playing");
    assert_eq!(
        host.transport_wake_deadline_ms(),
        Some(host.now_ms() + FRAME_MS)
    );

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
        .review()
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
        host.preview_transport.builds(),
        1,
        "synced in place, not rebuilt"
    );

    // A review rebuilt later (backward seek) reads the same source.
    host.transport_apply(TransportCommand::SeekTo(50));
    frame(&mut host, 0);
    assert_eq!(host.preview_transport.builds(), 2);
    assert_eq!(review_image_src(&host).as_deref(), Some(accepted));
}

/// Whether the bar offers the "Reduce motion" chip in this host's view.
fn shows_reduced_motion_chip(host: &WidgetHostNative) -> bool {
    let canvas = host.preview_transport_canvas(VIEWPORT.0, VIEWPORT.1);
    host.with_transport_view(|view| view.layout(canvas).expect("bar fits").chip.is_some())
        .expect("bar visible")
}

#[test]
fn a_document_that_requests_reduced_motion_shows_the_chip() {
    assert!(!shows_reduced_motion_chip(&live_host(true)), "control");

    let mut requesting = document(true);
    requesting.motion = Some(jian_ops_schema::motion::MotionPreference::Reduced);
    assert!(shows_reduced_motion_chip(&live_host_with(requesting)));
}

#[test]
fn the_host_preference_shows_the_chip_for_a_document_that_does_not_ask() {
    let mut host = WidgetHostNative::new();
    host.install_imported_state(EditorState::from_document(document(true)));
    host.editor_state.editor_ui.reduced_motion = true;
    host.last_viewport_w = VIEWPORT.0;
    host.last_viewport_h = VIEWPORT.1;
    host.set_now_ms(LATE_CLOCK_MS);
    assert!(host.enter_preview(VIEWPORT));
    frame(&mut host, 300);
    assert!(shows_reduced_motion_chip(&host));
}
