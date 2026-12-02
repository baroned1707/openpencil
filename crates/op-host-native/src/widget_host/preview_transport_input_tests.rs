//! Pointer and key input of the Preview transport bar through the host's real
//! press / move / release / wheel / key entry points.

use super::tests::{frame, live_host};
use crate::widget_host::WidgetHostNative;
use op_editor_core::editor_ui_state::PreviewTransportMode;
use op_editor_host_core::preview_transport::TransportCommand;
use op_editor_ui::widgets::preview_transport_bar::TransportLayout;
use op_editor_ui::{Point2D, Rect};

const VIEWPORT: (f32, f32) = (1000.0, 700.0);

fn layout(host: &WidgetHostNative) -> TransportLayout {
    let canvas = host.preview_transport_canvas(VIEWPORT.0, VIEWPORT.1);
    host.with_transport_view(|view| view.layout(canvas).expect("bar fits"))
        .expect("bar visible")
}

fn centre(rect: Rect) -> Point2D {
    Point2D::new(
        rect.origin.x + rect.size.x / 2.0,
        rect.origin.y + rect.size.y / 2.0,
    )
}

fn state(host: &WidgetHostNative) -> &op_editor_core::editor_ui_state::PreviewTransportState {
    &host.editor_state.editor_ui.preview_transport
}

/// A full click: move onto the point, press, release.
fn click(host: &mut WidgetHostNative, point: Point2D) {
    host.apply_cursor_move(point.x, point.y);
    host.apply_press(point.x, point.y, VIEWPORT.0, VIEWPORT.1);
    host.apply_release_with_viewport(VIEWPORT.0, VIEWPORT.1);
    frame(host, 16);
}

/// A time on the ruler as a screen x.
fn ruler_x(host: &WidgetHostNative, fraction: f32) -> f32 {
    let track = layout(host).track;
    track.origin.x + track.size.x * fraction
}

fn ruler_y(host: &WidgetHostNative) -> f32 {
    centre(layout(host).track).y
}

#[test]
fn clicking_pause_enters_review_paused_at_the_live_position() {
    let mut host = live_host(true);
    frame(&mut host, 300);
    let button = centre(layout(&host).play_pause);
    click(&mut host, button);
    assert_eq!(state(&host).mode, PreviewTransportMode::Review);
    assert!(!state(&host).playing);
    assert!(state(&host).playhead_ms >= 300);
    assert!(host.preview_transport.review().is_some());

    let button = centre(layout(&host).play_pause);
    click(&mut host, button);
    assert!(state(&host).playing, "the same button plays again");
}

#[test]
fn a_release_away_from_the_pressed_button_does_nothing() {
    let mut host = live_host(true);
    let button = centre(layout(&host).play_pause);
    host.apply_cursor_move(button.x, button.y);
    host.apply_press(button.x, button.y, VIEWPORT.0, VIEWPORT.1);
    host.apply_cursor_move(button.x + 300.0, button.y - 200.0);
    host.apply_release_with_viewport(VIEWPORT.0, VIEWPORT.1);
    assert_eq!(state(&host).mode, PreviewTransportMode::Live);
}

#[test]
fn the_speed_segment_and_the_live_button_work() {
    let mut host = live_host(true);
    let quarter = layout(&host).speeds[2].1;
    let target = centre(quarter);
    click(&mut host, target);
    assert_eq!(state(&host).mode, PreviewTransportMode::Review);
    assert_eq!(
        state(&host).speed,
        op_editor_core::editor_ui_state::PlaybackSpeed::Quarter
    );

    let live = layout(&host).live.expect("Live button in Review");
    let target = centre(live);
    click(&mut host, target);
    assert_eq!(state(&host).mode, PreviewTransportMode::Live);
    assert!(host.preview_transport.review().is_none());
}

#[test]
fn the_ruler_seeks_on_press_and_follows_the_pointer_off_the_bar() {
    let mut host = live_host(true);
    let (y, start_x) = (ruler_y(&host), ruler_x(&host, 0.25));
    host.apply_cursor_move(start_x, y);
    host.apply_press(start_x, y, VIEWPORT.0, VIEWPORT.1);
    assert_eq!(state(&host).mode, PreviewTransportMode::Review);
    assert!(state(&host).dragging);
    assert!((state(&host).playhead_ms as i64 - 250).abs() <= 2);

    // Far above the bar, over the Preview content: still the drag's.
    host.apply_cursor_move(ruler_x(&host, 0.75), 120.0);
    assert!((state(&host).playhead_ms as i64 - 750).abs() <= 2);
    host.apply_cursor_move(VIEWPORT.0 - 1.0, 120.0);
    assert_eq!(state(&host).playhead_ms, 1000, "clamped to the ruler end");

    host.apply_release_with_viewport(VIEWPORT.0, VIEWPORT.1);
    assert!(!state(&host).dragging);
    host.apply_cursor_move(ruler_x(&host, 0.1), 120.0);
    assert_eq!(state(&host).playhead_ms, 1000, "no longer following");

    frame(&mut host, 16);
    assert!(host.preview_transport.review().is_some());
}

#[test]
fn a_drag_costs_one_review_rebuild_per_frame() {
    let mut host = live_host(true);
    let y = ruler_y(&host);
    host.apply_press(ruler_x(&host, 0.9), y, VIEWPORT.0, VIEWPORT.1);
    frame(&mut host, 0);
    let builds = host.preview_transport.builds();
    for fraction in [0.7, 0.5, 0.2, 0.4] {
        host.apply_cursor_move(ruler_x(&host, fraction), y);
    }
    frame(&mut host, 0);
    assert_eq!(host.preview_transport.builds(), builds + 1);
    host.apply_release_with_viewport(VIEWPORT.0, VIEWPORT.1);
}

#[test]
fn the_bar_takes_its_presses_and_review_takes_none_for_the_live_runtime() {
    let mut host = live_host(true);
    let pill = layout(&host).pill;
    // A press on dead pill space is still the bar's.
    host.apply_press(
        pill.origin.x + 2.0,
        pill.origin.y + 2.0,
        VIEWPORT.0,
        VIEWPORT.1,
    );
    host.apply_release_with_viewport(VIEWPORT.0, VIEWPORT.1);
    assert!(host.preview_pressed_pids.is_empty());
    assert!(host.preview_transport_has_focus());

    // A point on the Preview content (inside the device frame, off the bar).
    let frame_geometry = host.preview_device_frame.as_ref().expect("device frame");
    let content = Point2D::new(
        frame_geometry.content_origin.x + 100.0 * frame_geometry.fit,
        frame_geometry.content_origin.y + 100.0 * frame_geometry.fit,
    );
    // Control: Live registers a press on the content, so Review's refusals below mean something.
    host.preview_dispatch_press(content.x, content.y, VIEWPORT.0, VIEWPORT.1);
    assert!(!host.preview_pressed_pids.is_empty());
    host.preview_dispatch_release();
    assert!(host.preview_pressed_pids.is_empty());

    host.transport_apply(TransportCommand::PlayPause);
    frame(&mut host, 16);
    assert!(!host.preview_dispatch_press(content.x, content.y, VIEWPORT.0, VIEWPORT.1));
    assert!(
        host.preview_pressed_pids.is_empty(),
        "Review gave the runtime no Down"
    );
    assert!(!host.preview_dispatch_move(content.x, content.y));
    assert!(!host.preview_dispatch_wheel(content.x, content.y, 0.0, 10.0, VIEWPORT.0, VIEWPORT.1));
    assert!(!host.preview_dispatch_text("a"));
    assert!(host.preview_pressed_pids.is_empty());
}

#[test]
fn keys_act_only_while_the_bar_has_focus_and_escape_still_exits() {
    let mut host = live_host(true);
    assert!(!host.preview_dispatch_key("ArrowRight", false));
    assert_eq!(
        state(&host).mode,
        PreviewTransportMode::Live,
        "no focus, no effect"
    );

    // Focus the bar by pressing dead space on the pill.
    let pill = layout(&host).pill;
    host.apply_press(
        pill.origin.x + 2.0,
        pill.origin.y + 2.0,
        VIEWPORT.0,
        VIEWPORT.1,
    );
    host.apply_release_with_viewport(VIEWPORT.0, VIEWPORT.1);
    assert!(host.preview_transport_has_focus());

    host.transport_apply(TransportCommand::SeekTo(500));
    host.transport_apply(TransportCommand::PlayPause);
    assert!(host.preview_dispatch_key("ArrowRight", false));
    assert_eq!(state(&host).playhead_ms, 600);
    assert!(host.preview_dispatch_key("ArrowLeft", true));
    assert_eq!(
        state(&host).playhead_ms,
        0,
        "Shift+Left is a 1 s step, clamped at 0"
    );
    assert!(host.preview_dispatch_key("PageUp", false));
    assert_eq!(state(&host).playhead_ms, 1000);
    assert!(host.preview_dispatch_key("Home", false));
    assert_eq!(state(&host).playhead_ms, 0);
    assert!(host.preview_dispatch_key("End", false));
    assert_eq!(state(&host).playhead_ms, 1000);
    assert!(host.preview_dispatch_key("PageDown", false));
    assert_eq!(state(&host).playhead_ms, 0);

    assert!(!state(&host).playing);
    assert!(host.preview_dispatch_text(" "), "Space toggles play");
    assert!(state(&host).playing);

    // Pressing on the Preview content takes the focus away again.
    host.apply_press(100.0, 300.0, VIEWPORT.0, VIEWPORT.1);
    host.apply_release_with_viewport(VIEWPORT.0, VIEWPORT.1);
    assert!(!host.preview_transport_has_focus());
    assert!(!host.preview_dispatch_key("Home", false));

    // Focus again: Escape is not a bar key and still exits Preview.
    host.apply_press(
        pill.origin.x + 2.0,
        pill.origin.y + 2.0,
        VIEWPORT.0,
        VIEWPORT.1,
    );
    host.apply_release_with_viewport(VIEWPORT.0, VIEWPORT.1);
    assert!(!host.preview_dispatch_key("Escape", false));
    assert!(host.apply_escape());
    let exiting = host.preview.is_none()
        || matches!(
            host.preview_mode_transition.as_ref().map(|t| t.kind()),
            Some(crate::preview::ModeTransitionKind::Exit)
        );
    assert!(exiting, "Escape started leaving Preview");
}

#[test]
fn the_wheel_over_the_bar_scrolls_its_rows() {
    let rows: String = (0..6)
        .map(|index| {
            format!(
                r##"{{"type":"rectangle","id":"r{index}","x":0,"y":{y},"width":20,"height":20,
                "opacity":1,"animations":[{{"trigger":"mount","durationMs":500,"easing":"linear",
                "keyframes":[{{"offset":0,"values":{{"opacity":0}}}},{{"offset":1,"values":{{"opacity":1}}}}]}}]}}"##,
                y = index * 30
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    let doc = jian_ops_schema::load_str(&format!(
        r##"{{"version":"1.1","formatVersion":"1.1","id":"rows",
        "app":{{"name":"rows","version":"1","id":"rows"}},
        "children":[{{"type":"frame","id":"screen","x":0,"y":0,"width":390,"height":844,
        "children":[{rows}]}}]}}"##
    ))
    .expect("rows fixture")
    .value;
    let mut host = WidgetHostNative::new();
    host.install_imported_state(op_editor_core::EditorState::from_document(doc));
    host.last_viewport_w = VIEWPORT.0;
    host.last_viewport_h = VIEWPORT.1;
    assert!(host.enter_preview(VIEWPORT));
    frame(&mut host, 300);

    let over = centre(layout(&host).play_pause);
    assert!(host.apply_wheel(over.x, over.y, 1.0, VIEWPORT.0, VIEWPORT.1));
    assert_eq!(host.preview_transport.scroll_rows(), 1);
    for _ in 0..5 {
        host.apply_wheel(over.x, over.y, 1.0, VIEWPORT.0, VIEWPORT.1);
    }
    assert_eq!(
        host.preview_transport.scroll_rows(),
        2,
        "clamped to the last page of rows"
    );
    host.apply_wheel(over.x, over.y, -1.0, VIEWPORT.0, VIEWPORT.1);
    assert_eq!(host.preview_transport.scroll_rows(), 1);
}

#[test]
fn a_press_handled_by_the_top_bar_takes_the_keyboard_away_from_the_bar() {
    let mut host = live_host(true);
    host.editor_state.editor_ui.home.hide();
    let pill = layout(&host).pill;
    host.apply_press(
        pill.origin.x + 2.0,
        pill.origin.y + 2.0,
        VIEWPORT.0,
        VIEWPORT.1,
    );
    host.apply_release_with_viewport(VIEWPORT.0, VIEWPORT.1);
    assert!(host.preview_transport_has_focus());

    // The TopBar tier consumes this press before the Preview tier is reached.
    let top_bar = Rect {
        origin: Point2D::new(0.0, 0.0),
        size: Point2D::new(VIEWPORT.0, op_editor_ui::widgets::TOP_BAR_HEIGHT),
    };
    let home = op_editor_ui::widgets::TopBar::for_editor_ui(&host.editor_state.editor_ui)
        .home_button_rect(top_bar);
    let point = centre(home);
    host.apply_press(point.x, point.y, VIEWPORT.0, VIEWPORT.1);
    host.apply_release_with_viewport(VIEWPORT.0, VIEWPORT.1);
    assert!(
        host.editor_state.editor_ui.pending_file_action.is_some(),
        "control: the TopBar took the press"
    );
    assert!(!host.preview_transport_has_focus());
    assert!(
        !host.preview_dispatch_text(" "),
        "Space is no longer the bar's"
    );
    assert_eq!(state(&host).mode, PreviewTransportMode::Live);
}

#[test]
fn moving_onto_the_bar_clears_the_hover_of_the_content_under_it() {
    use jian_core::gesture::pointer::{PointerKind, PointerPhase};
    let mut host = live_host(true);
    let now_ms = host.now_ms();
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
    let hovered = |host: &WidgetHostNative| {
        host.preview
            .as_ref()
            .expect("live")
            .interaction()
            .hovered_node()
            .map(str::to_owned)
    };
    assert_eq!(hovered(&host).as_deref(), Some("toggle"), "control");

    let on_bar = centre(layout(&host).pill);
    host.apply_cursor_move(on_bar.x, on_bar.y);
    assert_eq!(hovered(&host), None);
}

#[test]
fn the_bar_floats_above_the_status_bar() {
    let mut host = live_host(true);
    let status = host
        .status_bar_rect(VIEWPORT.0, VIEWPORT.1)
        .expect("the StatusBar paints at this size");
    let pill = layout(&host).pill;
    assert!(
        pill.origin.y + pill.size.y <= status.origin.y,
        "pill {pill:?} must end above the StatusBar {status:?}"
    );

    // The control that used to sit under the StatusBar's column still works.
    let right_end = Point2D::new(pill.origin.x + pill.size.x - 4.0, pill.origin.y + 4.0);
    host.apply_cursor_move(right_end.x, right_end.y);
    assert!(host.transport_hover(right_end.x, right_end.y, VIEWPORT.0, VIEWPORT.1));
    let play = centre(layout(&host).play_pause);
    click(&mut host, play);
    assert_eq!(state(&host).mode, PreviewTransportMode::Review);
}
