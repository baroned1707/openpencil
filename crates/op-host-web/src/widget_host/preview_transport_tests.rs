//! Web wiring of the Preview transport bar, without a browser: a bare
//! `WidgetHost` with a Preview session set directly (the seam
//! `preview_hover_tests.rs` uses), driven through the real press / release /
//! cursor / wheel entries and the real paint pass.
//!
//! Not covered here (needs a browser): the DOM listeners in
//! `canvaskit/mount_keyboard.rs` that turn a keydown into `apply_preview_key`
//! / `apply_preview_text`, the rAF pump that repaints while Review plays, and
//! the CanvasKit backend itself.

#![cfg(all(test, feature = "canvaskit"))]

use super::WidgetHost;
use op_editor_core::editor_ui_state::PreviewTransportMode;
use op_editor_core::{EditorState, PreviewDeviceKind};
use op_editor_ui::widgets::preview_transport_bar::TransportLayout;
use op_editor_ui::{Color, Point2D, Rect, RenderBackend, TextLayout};
use std::collections::BTreeMap;

pub(super) const VIEWPORT: (f32, f32) = (1000.0, 700.0);
/// A late host clock: a review session that read it would freeze.
const LATE_CLOCK_MS: u64 = 600_000;

#[derive(Default)]
pub(super) struct RecordingBackend {
    texts: Vec<String>,
    /// Where each text run was drawn, in draw order.
    pub(super) text_points: Vec<Point2D>,
}

impl RenderBackend for RecordingBackend {
    fn begin_frame(&mut self) {}
    fn end_frame(&mut self) {}
    fn fill_rect(&mut self, _: Rect, _: Color) {}
    fn stroke_rect(&mut self, _: Rect, _: Color, _: f32) {}
    fn draw_text(&mut self, layout: &TextLayout, at: Point2D) {
        self.text_points.push(at);
        self.texts
            .extend(layout.runs().iter().map(|run| run.content.clone()));
    }
    fn clip_rect(&mut self, _: Rect) {}
    fn stroke_line(&mut self, _: Point2D, _: Point2D, _: Color, _: f32) {}
    fn fill_round_rect(&mut self, _: Rect, _: f32, _: Color) {}
    fn stroke_round_rect(&mut self, _: Rect, _: f32, _: Color, _: f32) {}
    fn stroke_svg_path(&mut self, _: &str, _: Point2D, _: f32, _: Color, _: f32) {}
    fn save(&mut self) {}
    fn restore(&mut self) {}
    fn translate(&mut self, _: Point2D) {}
    fn resize(&mut self, _: u32, _: u32) {}
    fn dpi_scale(&self) -> f32 {
        1.0
    }
    fn measure_text(&mut self, text: &str, size: f32) -> f32 {
        text.chars().count() as f32 * size * 0.5
    }
}

fn document(animated: bool, image_src: Option<&str>) -> jian_ops_schema::PenDocument {
    let animation = if animated {
        r##","animations":[{"trigger":"mount","keyframes":[
            {"offset":0,"values":{"opacity":0}},
            {"offset":1,"values":{"opacity":1}}
        ],"durationMs":1000,"easing":"linear"}]"##
    } else {
        ""
    };
    let body = match image_src {
        Some(src) => format!(
            r##"{{"type":"image","id":"photo","name":"Photo","x":16,"y":24,"width":120,
            "height":120,"opacity":1,"src":"{src}"{animation}}}"##
        ),
        None => format!(
            r##"{{"type":"rectangle","id":"hero","name":"Hero","x":16,"y":24,
            "width":358,"height":180,"opacity":1,
            "fill":[{{"type":"solid","color":"#111111"}}]{animation}}},
            {{"type":"switch","id":"toggle","x":32,"y":300,"width":44,"height":24}}"##
        ),
    };
    jian_ops_schema::load_str(&format!(
        r##"{{"version":"1.1","formatVersion":"1.1","id":"transport",
        "app":{{"name":"transport","version":"1","id":"transport"}},
        "children":[{{"type":"frame","id":"screen","x":0,"y":0,"width":390,"height":844,
        "fill":[{{"type":"solid","color":"#ffffff"}}],"children":[{body}]}}]}}"##
    ))
    .expect("transport fixture parses")
    .value
}

/// A host in Live Preview (Canvas segment) whose lifecycle has begun, with a
/// late host clock.
pub(super) fn live_host_with(document: jian_ops_schema::PenDocument) -> WidgetHost {
    let mut host = WidgetHost::new();
    host.editor_state = EditorState::from_document(document);
    host.editor_state.editor_ui.preview.mode = true;
    host.editor_state_dirty = true;
    host.last_viewport_w = VIEWPORT.0;
    host.last_viewport_h = VIEWPORT.1;
    host.set_clocks(LATE_CLOCK_MS, 0);
    let mut session = op_preview_core::PreviewSession::enter(
        &host.editor_state.doc,
        VIEWPORT,
        &BTreeMap::new(),
        0,
        false,
        false,
        jian_core::layout::measure::default_backend(),
        LATE_CLOCK_MS,
    )
    .expect("live session");
    session.set_now_ms(LATE_CLOCK_MS + 300);
    session.begin_lifecycle(LATE_CLOCK_MS + 300);
    host.preview = Some(session);
    host.set_preview_device(PreviewDeviceKind::Canvas, VIEWPORT.0, VIEWPORT.1);
    host.set_clocks(LATE_CLOCK_MS + 300, 0);
    frame(&mut host, 0);
    host
}

pub(super) fn live_host(animated: bool) -> WidgetHost {
    live_host_with(document(animated, None))
}

/// One frame of `ms` host time through the real paint pass; returns the painted texts.
pub(super) fn frame(host: &mut WidgetHost, ms: u64) -> (u64, Vec<String>) {
    host.set_clocks(host.now_ms + ms, 0);
    let mut backend = RecordingBackend::default();
    host.paint_editor(&mut backend, VIEWPORT.0, VIEWPORT.1);
    (host.now_ms, backend.texts)
}

pub(super) fn state(host: &WidgetHost) -> &op_editor_core::editor_ui_state::PreviewTransportState {
    &host.editor_state.editor_ui.preview_transport
}

pub(super) fn bar_layout(host: &WidgetHost) -> TransportLayout {
    let canvas = host.preview_transport_canvas(VIEWPORT.0, VIEWPORT.1);
    host.with_transport_view(|view| view.layout(canvas).expect("bar fits"))
        .expect("bar visible")
}

pub(super) fn centre(rect: Rect) -> Point2D {
    Point2D::new(
        rect.origin.x + rect.size.x / 2.0,
        rect.origin.y + rect.size.y / 2.0,
    )
}

/// A full click: move onto the point, press, release, one frame.
pub(super) fn click(host: &mut WidgetHost, point: Point2D) {
    host.apply_cursor_move(point.x, point.y);
    host.apply_press(point.x, point.y, VIEWPORT.0, VIEWPORT.1);
    host.apply_release_with_viewport(VIEWPORT.0, VIEWPORT.1);
    frame(host, 16);
}

/// A point on the Preview content (the document's top-left), well off the bar.
fn content_point(host: &WidgetHost) -> Point2D {
    let (canvas_x, canvas_y, _, _) = host.canvas_region(VIEWPORT.0, VIEWPORT.1);
    let viewport = host.editor_state.viewport;
    Point2D::new(
        canvas_x + viewport.pan_x + 200.0 * viewport.zoom,
        canvas_y + viewport.pan_y + 150.0 * viewport.zoom,
    )
}

#[test]
fn the_paint_pass_draws_the_bar_over_the_preview() {
    let mut host = live_host(true);
    let (_, texts) = frame(&mut host, 16);
    assert!(texts.contains(&"All motion".to_owned()), "{texts:?}");
    assert!(!texts.contains(&"Review: not interactive".to_owned()));

    let (_, still) = frame(&mut live_host(false), 16);
    assert!(
        !still.contains(&"All motion".to_owned()),
        "a document without animations paints no bar"
    );
}

#[test]
fn clicking_pause_enters_review_and_the_frame_loop_moves_the_playhead() {
    let mut host = live_host(true);
    frame(&mut host, 300);
    let button = centre(bar_layout(&host).play_pause);
    click(&mut host, button);
    assert_eq!(state(&host).mode, PreviewTransportMode::Review);
    assert!(!state(&host).playing);
    assert!(state(&host).playhead_ms >= 300);
    assert!(
        host.preview_transport.review().is_some(),
        "built in a frame"
    );
    let (_, texts) = frame(&mut host, 16);
    assert!(texts.contains(&"Review: not interactive".to_owned()));

    let before = state(&host).playhead_ms;
    let button = centre(bar_layout(&host).play_pause);
    click(&mut host, button);
    assert!(state(&host).playing);
    frame(&mut host, 100);
    assert!(
        state(&host).playhead_ms > before,
        "the paint pass ticks the bar from the host clock"
    );
    assert_eq!(host.preview_transport.builds(), 1, "forward never rebuilds");
}

#[test]
fn the_pump_keeps_waking_while_review_plays_and_rests_when_it_is_paused() {
    let mut host = live_host(true);
    let button = centre(bar_layout(&host).play_pause);
    click(&mut host, button);
    assert_eq!(state(&host).mode, PreviewTransportMode::Review);
    frame(&mut host, 16);
    assert_eq!(
        host.transport_wake_deadline_ms(),
        None,
        "paused and caught up: the bar asks for no frames"
    );

    let button = centre(bar_layout(&host).play_pause);
    click(&mut host, button);
    assert!(state(&host).playing);
    let next_frame = host.now_ms + op_editor_host_core::preview_transport::FRAME_MS;
    assert_eq!(host.transport_wake_deadline_ms(), Some(next_frame));
    // The pump asks the folded deadline, which now includes the bar's.
    assert!(host
        .preview_wake_deadline_ms()
        .is_some_and(|deadline| deadline <= next_frame));
    assert!(host.next_animation_deadline_ms().is_some());
}

#[test]
fn the_ruler_seeks_on_press_and_follows_the_pointer_off_the_bar() {
    let mut host = live_host(true);
    let track = bar_layout(&host).track;
    let y = centre(track).y;
    let start_x = track.origin.x + track.size.x * 0.25;
    host.apply_cursor_move(start_x, y);
    host.apply_press(start_x, y, VIEWPORT.0, VIEWPORT.1);
    assert_eq!(state(&host).mode, PreviewTransportMode::Review);
    assert!(state(&host).dragging);
    let first = state(&host).playhead_ms;
    assert!((200..=300).contains(&first), "25% of 1000 ms: {first}");

    // Far off the bar, above it: the drag keeps following the x.
    let end_x = track.origin.x + track.size.x * 0.75;
    assert!(host.apply_cursor_move(end_x, 40.0));
    assert!(state(&host).playhead_ms > first);
    frame(&mut host, 0);
    host.apply_release_with_viewport(VIEWPORT.0, VIEWPORT.1);
    assert!(!state(&host).dragging);
}

#[test]
fn review_gives_the_live_runtime_no_pointer_input() {
    let mut host = live_host(true);
    let content = content_point(&host);
    // Control: Live registers the press, so Review's refusals mean something.
    host.apply_press(content.x, content.y, VIEWPORT.0, VIEWPORT.1);
    assert!(!host.preview_pressed_pids.is_empty());
    host.apply_release_with_viewport(VIEWPORT.0, VIEWPORT.1);
    assert!(host.preview_pressed_pids.is_empty());

    let button = centre(bar_layout(&host).play_pause);
    click(&mut host, button);
    assert!(host.transport_in_review());
    host.apply_press(content.x, content.y, VIEWPORT.0, VIEWPORT.1);
    assert!(
        host.preview_pressed_pids.is_empty(),
        "Review gave the runtime no Down"
    );
    host.apply_release_with_viewport(VIEWPORT.0, VIEWPORT.1);
    assert!(!host.apply_preview_text("a"));
}

#[test]
fn tab_in_review_is_swallowed_without_touching_the_live_runtime() {
    let mut host = live_host(true);
    frame(&mut host, 16);
    assert!(!host.editor_state_dirty, "a settled frame");
    assert!(host.apply_preview_focus(false), "Live: Tab moves focus");
    assert!(
        host.editor_state_dirty,
        "control: Live focus change repaints"
    );

    let button = centre(bar_layout(&host).play_pause);
    click(&mut host, button);
    assert!(host.transport_in_review());
    frame(&mut host, 16);
    assert!(!host.editor_state_dirty, "a settled frame");
    // Reported as used, so the browser keeps DOM focus on the canvas, but the
    // Live runtime's focus did not move (it would have marked the host dirty).
    assert!(host.apply_preview_focus(false));
    assert!(!host.editor_state_dirty);
}

#[test]
fn keys_reach_the_bar_only_while_it_has_focus() {
    let mut host = live_host(true);
    assert!(
        !host.apply_preview_text(" "),
        "an unfocused bar takes no Space"
    );
    assert_eq!(state(&host).mode, PreviewTransportMode::Live);

    let pill = bar_layout(&host).pill;
    host.apply_press(
        pill.origin.x + 2.0,
        pill.origin.y + 2.0,
        VIEWPORT.0,
        VIEWPORT.1,
    );
    host.apply_release_with_viewport(VIEWPORT.0, VIEWPORT.1);
    assert!(host.preview_transport_has_focus());

    assert!(host.apply_preview_text(" "), "Space toggles play");
    assert_eq!(state(&host).mode, PreviewTransportMode::Review);
    assert!(!state(&host).playing);
    assert!(host.apply_preview_key("End", false));
    assert_eq!(state(&host).playhead_ms, 1000);
    assert!(host.apply_preview_key("PageUp", false));
    assert!(host.apply_preview_key("Home", false));
    assert_eq!(state(&host).playhead_ms, 0);
    assert!(
        !host.apply_preview_key("Escape", false),
        "Escape is not a bar key"
    );
}

#[test]
fn the_wheel_over_the_bar_is_the_bars() {
    let mut host = live_host(true);
    let pill = bar_layout(&host).pill;
    let over_bar = centre(pill);
    let zoom = host.editor_state.viewport.zoom;
    assert!(host.apply_wheel(over_bar.x, over_bar.y, 10.0, VIEWPORT.0, VIEWPORT.1));
    assert_eq!(
        host.editor_state.viewport.zoom, zoom,
        "the bar took the wheel; the canvas did not zoom"
    );

    let content = content_point(&host);
    host.apply_wheel(content.x, content.y, 10.0, VIEWPORT.0, VIEWPORT.1);
    assert_ne!(
        host.editor_state.viewport.zoom, zoom,
        "control: off the bar the same wheel zooms the canvas"
    );
}

#[test]
fn exiting_preview_clears_the_review_session() {
    let mut host = live_host(true);
    let button = centre(bar_layout(&host).play_pause);
    click(&mut host, button);
    assert!(host.preview_transport.review().is_some());

    host.exit_preview(VIEWPORT.0, VIEWPORT.1);
    assert!(host.preview_transport.review().is_none());
    assert_eq!(state(&host).mode, PreviewTransportMode::Live);
    assert_eq!(state(&host).ruler_ms, 0);
}

#[test]
fn an_image_accepted_during_review_reaches_the_review_session() {
    let placeholder = "placeholder://image-search-failed";
    let mut host = live_host_with(document(true, Some(placeholder)));
    host.refresh_layout_scene();
    host.preview
        .as_mut()
        .expect("live")
        .bind_asset_source(host.document_epoch, host.editor_state.document_generation());
    frame(&mut host, 300);
    let button = centre(bar_layout(&host).play_pause);
    click(&mut host, button);
    let review_src = |host: &WidgetHost| {
        host.preview_transport
            .review()
            .expect("review session")
            .sampled_scene()
            .active_page()
            .and_then(|page| page.find("photo"))
            .and_then(|photo| photo.image_src.as_deref().map(str::to_owned))
    };
    assert_eq!(review_src(&host).as_deref(), Some(placeholder));
    let builds = host.preview_transport.builds();

    let accepted = "op-image:accepted-photo";
    host.editor_state.doc = document(true, Some(accepted));
    host.editor_state.mark_document_changed();
    host.mark_dirty();
    host.refresh_layout_scene();
    assert_eq!(review_src(&host).as_deref(), Some(accepted));
    assert_eq!(
        host.preview_transport.builds(),
        builds,
        "synced in place, not rebuilt"
    );
}

#[test]
fn a_press_handled_by_the_top_bar_takes_the_keyboard_away_from_the_bar() {
    let mut host = live_host(true);
    host.editor_state.editor_ui.home.hide();
    let pill = bar_layout(&host).pill;
    host.apply_press(
        pill.origin.x + 2.0,
        pill.origin.y + 2.0,
        VIEWPORT.0,
        VIEWPORT.1,
    );
    host.apply_release_with_viewport(VIEWPORT.0, VIEWPORT.1);
    assert!(host.preview_transport_has_focus());

    // The TopBar tier consumes this press before the canvas tier is reached.
    let top_bar = Rect {
        origin: Point2D::new(0.0, 0.0),
        size: Point2D::new(VIEWPORT.0, op_editor_ui::widgets::TOP_BAR_HEIGHT),
    };
    let home = op_editor_ui::widgets::TopBar::for_editor_ui(&host.editor_state.editor_ui)
        .export_button_rect(top_bar);
    let point = centre(home);
    host.apply_press(point.x, point.y, VIEWPORT.0, VIEWPORT.1);
    host.apply_release_with_viewport(VIEWPORT.0, VIEWPORT.1);
    assert!(
        host.editor_state.editor_ui.export_quick_menu_open,
        "control: the TopBar took the press"
    );
    assert!(!host.preview_transport_has_focus());
    assert!(
        !host.apply_preview_text(" "),
        "Space is no longer the bar's"
    );
    assert_eq!(state(&host).mode, PreviewTransportMode::Live);
}

#[test]
fn moving_onto_the_bar_clears_the_hover_of_the_content_under_it() {
    use jian_core::gesture::pointer::{PointerKind, PointerPhase};
    let mut host = live_host(true);
    let now_ms = host.now_ms;
    host.preview
        .as_mut()
        .expect("live")
        .dispatch_pointer_for_id_at(
            1,
            PointerKind::Mouse,
            40.0,
            310.0,
            PointerPhase::Hover,
            now_ms,
        );
    let hovered = |host: &WidgetHost| {
        host.preview
            .as_ref()
            .expect("live")
            .interaction()
            .hovered_node()
            .map(str::to_owned)
    };
    assert_eq!(hovered(&host).as_deref(), Some("toggle"), "control");

    let on_bar = centre(bar_layout(&host).pill);
    host.apply_cursor_move(on_bar.x, on_bar.y);
    assert_eq!(hovered(&host), None);
}

#[test]
fn the_bar_floats_above_the_status_bar() {
    let mut host = live_host(true);
    let status = host
        .status_bar_rect(VIEWPORT.0, VIEWPORT.1)
        .expect("the StatusBar paints at this size");
    let pill = bar_layout(&host).pill;
    assert!(
        pill.origin.y + pill.size.y <= status.origin.y,
        "pill {pill:?} must end above the StatusBar {status:?}"
    );

    let play = centre(bar_layout(&host).play_pause);
    click(&mut host, play);
    assert_eq!(state(&host).mode, PreviewTransportMode::Review);
}

#[test]
fn a_document_that_requests_reduced_motion_shows_the_chip() {
    let chip = |host: &WidgetHost| {
        let canvas = host.preview_transport_canvas(VIEWPORT.0, VIEWPORT.1);
        host.with_transport_view(|view| view.layout(canvas).expect("bar fits").chip.is_some())
            .expect("bar visible")
    };
    assert!(!chip(&live_host(true)), "control");

    let mut requesting = document(true, None);
    requesting.motion = Some(jian_ops_schema::motion::MotionPreference::Reduced);
    assert!(chip(&live_host_with(requesting)));
}
