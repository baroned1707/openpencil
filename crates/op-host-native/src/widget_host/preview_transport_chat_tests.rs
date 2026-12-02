//! The floating chat panel and the Preview transport bar share the bottom of
//! the canvas. While Preview runs the chat is neither painted nor hit, so the
//! bar's controls can be pressed; on exit the chat is back exactly as it was.

use super::tests::live_host;
use crate::widget_host::WidgetHostNative;
use op_editor_core::editor_ui_state::PreviewTransportMode;
use op_editor_core::ChatAnchor;
use op_editor_ui::{Point2D, Rect};

const VIEWPORT: (f32, f32) = (1000.0, 700.0);

/// The chat's stored layout: everything that decides where the panel sits.
fn chat_layout(host: &WidgetHostNative) -> (ChatAnchor, f32, f32, Option<(f32, f32)>, bool, bool) {
    let chat = &host.editor_state.chat;
    (
        chat.anchor,
        chat.panel_width,
        chat.panel_height,
        chat.panel_position,
        chat.collapsed,
        chat.maximized,
    )
}

/// An editor flagged as in Preview but with no session yet: the chat rect it
/// resolves is the floating panel that a live Preview would otherwise show.
fn floating_chat_rect() -> Rect {
    let mut host = WidgetHostNative::new();
    host.editor_state.editor_ui.preview.mode = true;
    host.ai_chat_rect(VIEWPORT.0, VIEWPORT.1)
        .expect("a floating chat panel")
}

#[test]
fn the_chat_is_hidden_in_preview_and_returns_unchanged_on_exit() {
    let resting = WidgetHostNative::new().ai_chat_rect(VIEWPORT.0, VIEWPORT.1);
    let mut host = live_host(true);
    let layout_before = chat_layout(&host);
    assert_eq!(host.ai_chat_rect(VIEWPORT.0, VIEWPORT.1), None);
    let inside = floating_chat_rect().origin;
    assert!(
        !host.chat_panel_surface_contains(inside.x + 4.0, inside.y + 4.0, VIEWPORT.0, VIEWPORT.1),
        "the hidden chat owns no point"
    );

    host.exit_preview();
    host.settle_mode_transition();
    host.set_now_ms(host.now_ms() + 1_000);
    host.settle_mode_transition();
    assert!(host.preview.is_none(), "teardown finished");
    assert_eq!(host.ai_chat_rect(VIEWPORT.0, VIEWPORT.1), resting);
    assert_eq!(chat_layout(&host), layout_before);
}

#[test]
fn a_press_on_play_under_the_chat_reaches_the_bar() {
    let mut host = live_host(true);
    let canvas = host.preview_transport_canvas(VIEWPORT.0, VIEWPORT.1);
    let play = host
        .with_transport_view(|view| view.layout(canvas).expect("bar fits").play_pause)
        .expect("bar visible");
    let centre = Point2D::new(
        play.origin.x + play.size.x / 2.0,
        play.origin.y + play.size.y / 2.0,
    );
    let chat = floating_chat_rect();
    assert!(
        centre.x >= chat.origin.x
            && centre.x < chat.origin.x + chat.size.x
            && centre.y >= chat.origin.y
            && centre.y < chat.origin.y + chat.size.y,
        "Play lies under the floating chat panel"
    );
    host.apply_cursor_move(centre.x, centre.y);
    host.apply_press(centre.x, centre.y, VIEWPORT.0, VIEWPORT.1);
    host.apply_release_with_viewport(VIEWPORT.0, VIEWPORT.1);
    assert_eq!(
        host.editor_state.editor_ui.preview_transport.mode,
        PreviewTransportMode::Review
    );
}
