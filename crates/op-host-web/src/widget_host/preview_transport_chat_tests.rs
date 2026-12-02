//! The floating chat panel and the Preview transport bar share the bottom of
//! the canvas. While Preview runs the chat is neither painted nor hit, so the
//! bar's controls can be pressed; on exit the chat is back exactly as it was.

#![cfg(all(test, feature = "canvaskit"))]

use super::preview_transport_tests::{
    bar_layout, centre, click, live_host, state, RecordingBackend, VIEWPORT,
};
use super::WidgetHost;
use op_editor_core::editor_ui_state::PreviewTransportMode;
use op_editor_core::ChatAnchor;
use op_editor_ui::{Point2D, Rect};

/// The chat's stored layout: everything that decides where the panel sits.
fn chat_layout(host: &WidgetHost) -> (ChatAnchor, bool, bool, bool) {
    let chat = &host.editor_state.chat;
    (
        chat.anchor,
        chat.is_minimized(),
        chat.collapsed,
        chat.maximized,
    )
}

/// An editor that is not in Preview, with the chat at its default layout.
fn resting_host() -> WidgetHost {
    WidgetHost::new()
}

/// An editor flagged as in Preview but with no session yet: the chat rect it
/// resolves is the floating panel that a live Preview would otherwise show.
fn floating_chat_host() -> WidgetHost {
    let mut host = WidgetHost::new();
    host.editor_state.editor_ui.preview.mode = true;
    host
}

/// The rect the floating chat panel takes at the default layout.
fn floating_chat_rect() -> Rect {
    floating_chat_host()
        .ai_chat_rect(VIEWPORT.0, VIEWPORT.1)
        .expect("a floating chat panel")
}

fn contains(rect: Rect, point: Point2D) -> bool {
    point.x >= rect.origin.x
        && point.x < rect.origin.x + rect.size.x
        && point.y >= rect.origin.y
        && point.y < rect.origin.y + rect.size.y
}

/// Where the paint pass drew text above the bar, inside the floating chat's rect.
fn texts_drawn_in_chat_above_the_bar(host: &mut WidgetHost, bar_top: f32) -> usize {
    let chat = floating_chat_rect();
    let mut backend = RecordingBackend::default();
    host.paint_editor(&mut backend, VIEWPORT.0, VIEWPORT.1);
    backend
        .text_points
        .iter()
        .filter(|point| contains(chat, **point) && point.y < bar_top)
        .count()
}

#[test]
fn the_chat_is_hidden_in_preview_and_returns_unchanged_on_exit() {
    let resting = resting_host().ai_chat_rect(VIEWPORT.0, VIEWPORT.1);
    let mut host = live_host(true);
    let layout_before = chat_layout(&host);
    assert_eq!(host.ai_chat_rect(VIEWPORT.0, VIEWPORT.1), None);

    host.exit_preview(VIEWPORT.0, VIEWPORT.1);
    assert!(host.preview.is_none(), "teardown finished");
    assert_eq!(host.ai_chat_rect(VIEWPORT.0, VIEWPORT.1), resting);
    assert_eq!(chat_layout(&host), layout_before);
}

#[test]
fn the_chat_paints_nothing_over_the_bar_in_preview() {
    // The probe must see the chat when Preview is off, or it proves nothing.
    let mut without_session = floating_chat_host();
    assert!(texts_drawn_in_chat_above_the_bar(&mut without_session, f32::MAX) > 0);

    let mut host = live_host(true);
    let bar_top = bar_layout(&host).pill.origin.y;
    assert_eq!(texts_drawn_in_chat_above_the_bar(&mut host, bar_top), 0);
}

#[test]
fn a_press_on_play_under_the_chat_reaches_the_bar() {
    let mut host = live_host(true);
    let play = centre(bar_layout(&host).play_pause);
    assert!(
        contains(floating_chat_rect(), play),
        "Play lies under the floating chat panel"
    );
    click(&mut host, play);
    assert_eq!(state(&host).mode, PreviewTransportMode::Review);
}
