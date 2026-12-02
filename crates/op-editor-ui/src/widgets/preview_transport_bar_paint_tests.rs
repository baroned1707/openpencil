//! Paint output of the Preview transport bar, recorded by a fake painter.

use super::tests::{canvas, strip, Fixture, RULER_MS};
use super::*;
use crate::widgets::PaintCx;
use crate::{Color, Point2D, Rect, RenderBackend, TextLayout, Theme};

/// One recorded draw call that matters to the bar.
#[derive(Debug, Clone, PartialEq)]
enum Command {
    FillRect(Rect, Color),
    FillRoundRect(Rect, Color),
    Oval(Rect, Color),
    Line,
    Path(String),
    Text(String),
}

#[derive(Default)]
struct RecordingBackend {
    commands: Vec<Command>,
}

impl RenderBackend for RecordingBackend {
    fn begin_frame(&mut self) {}
    fn end_frame(&mut self) {}
    fn fill_rect(&mut self, rect: Rect, color: Color) {
        self.commands.push(Command::FillRect(rect, color));
    }
    fn stroke_rect(&mut self, _: Rect, _: Color, _: f32) {}
    fn draw_text(&mut self, layout: &TextLayout, _: Point2D) {
        for run in layout.runs() {
            self.commands.push(Command::Text(run.content.clone()));
        }
    }
    fn clip_rect(&mut self, _: Rect) {}
    fn stroke_line(&mut self, _: Point2D, _: Point2D, _: Color, _: f32) {
        self.commands.push(Command::Line);
    }
    fn fill_round_rect(&mut self, rect: Rect, _: f32, color: Color) {
        self.commands.push(Command::FillRoundRect(rect, color));
    }
    fn stroke_round_rect(&mut self, _: Rect, _: f32, _: Color, _: f32) {}
    fn stroke_svg_path(&mut self, _: &str, _: Point2D, _: f32, _: Color, _: f32) {}
    fn fill_svg_path(&mut self, path: &str, _: Point2D, _: f32, _: f32, _: Color) {
        self.commands.push(Command::Path(path.to_owned()));
    }
    fn fill_oval(&mut self, rect: Rect, color: Color) {
        self.commands.push(Command::Oval(rect, color));
    }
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

fn paint(fixture: &Fixture) -> Vec<Command> {
    let mut backend = RecordingBackend::default();
    fixture.view().paint(
        &mut PaintCx {
            backend: &mut backend,
        },
        canvas(),
        &Theme::dark(),
    );
    backend.commands
}

fn texts(commands: &[Command]) -> Vec<&str> {
    commands
        .iter()
        .filter_map(|command| match command {
            Command::Text(text) => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

fn ovals(commands: &[Command]) -> usize {
    commands
        .iter()
        .filter(|command| matches!(command, Command::Oval(..)))
        .count()
}

#[test]
fn a_hidden_bar_paints_nothing() {
    let mut fixture = Fixture::new();
    fixture.state.set_ruler_ms(0);
    assert!(paint(&fixture).is_empty());
}

#[test]
fn review_shows_the_notice_and_live_does_not() {
    let live = paint(&Fixture::new());
    let review = paint(&Fixture::review());
    assert_ne!(live, review);
    assert!(!texts(&live).contains(&"Review: not interactive"));
    assert!(!texts(&live).contains(&"Live"));
    assert!(texts(&review).contains(&"Review: not interactive"));
    assert!(texts(&review).contains(&"Live"));
}

#[test]
fn a_notice_is_painted_in_live_and_replaces_the_review_notice() {
    let mut live = Fixture::new();
    live.notice = Some("Could not start the review");
    assert!(texts(&paint(&live)).contains(&"Could not start the review"));

    let mut review = Fixture::review();
    review.notice = Some("Could not start the review");
    let painted = paint(&review);
    assert!(texts(&painted).contains(&"Could not start the review"));
    assert!(!texts(&painted).contains(&"Review: not interactive"));
}

#[test]
fn playing_and_paused_use_different_glyphs() {
    let playing = paint(&Fixture::new());
    let mut paused_fixture = Fixture::new();
    paused_fixture.state.pause();
    paused_fixture.state.playing = false;
    let paused = paint(&paused_fixture);
    assert_ne!(playing, paused);
    let play_glyph = |commands: &[Command]| {
        commands
            .iter()
            .any(|command| matches!(command, Command::Path(path) if path == "M8 5v14l11-7z"))
    };
    assert!(!play_glyph(&playing));
    assert!(play_glyph(&paused));
}

#[test]
fn the_reduced_motion_chip_is_painted_only_when_asked_for() {
    let without = paint(&Fixture::new());
    let mut fixture = Fixture::new();
    fixture.reduced_motion = true;
    let with = paint(&fixture);
    assert_ne!(without, with);
    assert!(!texts(&without).contains(&"Reduce motion"));
    assert!(texts(&with).contains(&"Reduce motion"));
}

#[test]
fn dragging_highlights_the_thumb_with_a_halo() {
    let resting = paint(&Fixture::new());
    let mut fixture = Fixture::new();
    fixture.state.begin_drag();
    let dragging = paint(&fixture);
    assert_eq!(ovals(&dragging), ovals(&resting) + 1);
}

#[test]
fn the_selected_speed_segment_is_washed_with_the_accent() {
    let theme = Theme::dark();
    let mut fixture = Fixture::new();
    fixture.state.set_speed(PlaybackSpeed::Quarter);
    let commands = paint(&fixture);
    let layout = fixture.view().layout(canvas()).unwrap();
    let washed = |speed: PlaybackSpeed| {
        let region = layout
            .speeds
            .iter()
            .find(|(preset, _)| *preset == speed)
            .unwrap()
            .1;
        commands.contains(&Command::FillRoundRect(region, theme.accent))
    };
    assert!(washed(PlaybackSpeed::Quarter));
    assert!(!washed(PlaybackSpeed::Normal));
}

#[test]
fn hover_and_pressed_wash_a_button() {
    let resting = paint(&Fixture::new());
    let mut fixture = Fixture::new();
    fixture.hover = TransportHit::Restart;
    let hovered = paint(&fixture);
    fixture.hover = TransportHit::None;
    fixture.pressed = TransportHit::Restart;
    let pressed = paint(&fixture);
    assert_ne!(resting, hovered);
    assert_eq!(hovered, pressed);
}

#[test]
fn a_zero_length_strip_is_painted_as_a_tick_and_a_long_one_as_a_bar() {
    let theme = Theme::dark();
    let mut fixture = Fixture::new();
    fixture.strips = vec![strip("tick", 2500, 2500), strip("bar", 0, 5000)];
    fixture.strip_labels = vec!["Tick", "Bar"];
    let commands = paint(&fixture);
    let layout = fixture.view().layout(canvas()).unwrap();
    let tick = strip_bar_rect(layout.rows[0].cells.lane, &fixture.strips[0], RULER_MS);
    let bar = strip_bar_rect(layout.rows[1].cells.lane, &fixture.strips[1], RULER_MS);
    assert!(commands.contains(&Command::FillRect(tick, theme.primary)));
    assert!(commands
        .iter()
        .any(|command| matches!(command, Command::FillRoundRect(rect, _) if *rect == bar)));
    assert!(!commands
        .iter()
        .any(|command| matches!(command, Command::FillRoundRect(rect, _) if *rect == tick)));
    assert!(texts(&commands).contains(&"Tick"));
    assert!(texts(&commands).contains(&"All animations"));
}

#[test]
fn a_missing_node_name_falls_back_to_the_node_id() {
    let mut fixture = Fixture::new();
    fixture.strips = vec![strip("node-7", 0, 1000)];
    fixture.strip_labels = vec![];
    assert!(texts(&paint(&fixture)).contains(&"node-7"));
}

#[test]
fn the_readout_shows_the_playhead_time() {
    let mut fixture = Fixture::new();
    fixture.state.seek(1200);
    assert!(texts(&paint(&fixture)).contains(&"1.200 s"));
}
