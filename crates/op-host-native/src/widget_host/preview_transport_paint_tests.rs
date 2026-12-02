//! Paint of the Preview transport bar and of the review session, recorded by
//! a fake backend.

use super::tests::{frame, live_host};
use crate::widget_host::WidgetHostNative;
use op_editor_host_core::preview_transport::TransportCommand;
use op_editor_ui::{Color, ImageBlendMode, Point2D, Rect, RenderBackend, TextLayout};

const CANVAS: Rect = Rect {
    origin: Point2D { x: 0.0, y: 0.0 },
    size: Point2D {
        x: 1000.0,
        y: 700.0,
    },
};

#[derive(Default)]
struct RecordingBackend {
    texts: Vec<String>,
    composite_alphas: Vec<f32>,
}

impl RenderBackend for RecordingBackend {
    fn begin_frame(&mut self) {}
    fn end_frame(&mut self) {}
    fn fill_rect(&mut self, _: Rect, _: Color) {}
    fn stroke_rect(&mut self, _: Rect, _: Color, _: f32) {}
    fn draw_text(&mut self, layout: &TextLayout, _: Point2D) {
        for run in layout.runs() {
            self.texts.push(run.content.clone());
        }
    }
    fn clip_rect(&mut self, _: Rect) {}
    fn save(&mut self) {}
    fn push_composite_layer(&mut self, _: Rect, opacity: f32, _: ImageBlendMode) {
        self.composite_alphas.push(opacity);
    }
    fn restore(&mut self) {}
    fn translate(&mut self, _: Point2D) {}
    fn stroke_line(&mut self, _: Point2D, _: Point2D, _: Color, _: f32) {}
    fn fill_round_rect(&mut self, _: Rect, _: f32, _: Color) {}
    fn stroke_round_rect(&mut self, _: Rect, _: f32, _: Color, _: f32) {}
    fn stroke_svg_path(&mut self, _: &str, _: Point2D, _: f32, _: Color, _: f32) {}
    fn resize(&mut self, _: u32, _: u32) {}
    fn dpi_scale(&self) -> f32 {
        1.0
    }
    fn measure_text(&mut self, text: &str, size: f32) -> f32 {
        text.chars().count() as f32 * size * 0.5
    }
}

fn bar_texts(host: &WidgetHostNative) -> Vec<String> {
    let mut backend = RecordingBackend::default();
    host.paint_preview_transport(&mut backend, 1000.0, 700.0);
    backend.texts
}

#[test]
fn the_bar_paints_in_live_without_the_review_notice() {
    let mut host = live_host(true);
    host.transport_sync_strips();
    let texts = bar_texts(&host);
    assert!(texts.contains(&"All motion".to_owned()), "{texts:?}");
    assert!(!texts.contains(&"Review: not interactive".to_owned()));
    assert!(!texts.contains(&"Live".to_owned()));
}

#[test]
fn the_bar_says_review_is_not_interactive_and_offers_live() {
    let mut host = live_host(true);
    host.transport_apply(TransportCommand::PlayPause);
    frame(&mut host, 16);
    let texts = bar_texts(&host);
    assert!(
        texts.contains(&"Review: not interactive".to_owned()),
        "{texts:?}"
    );
    assert!(texts.contains(&"Live".to_owned()));
}

#[test]
fn a_document_without_animations_paints_no_bar() {
    let mut host = live_host(false);
    host.transport_sync_strips();
    assert!(bar_texts(&host).is_empty());
}

#[test]
fn a_failed_review_build_shows_its_notice_in_live() {
    let mut host = live_host(true);
    host.transport_apply(TransportCommand::PlayPause);
    host.transport_sync_review_with(|_, _| {
        Err(crate::preview::PreviewEnterError::BuildRuntime(
            "injected".into(),
        ))
    });
    let texts = bar_texts(&host);
    assert!(
        texts.contains(&"Review could not start".to_owned()),
        "{texts:?}"
    );
}

#[test]
fn review_paints_the_review_session_not_the_live_one() {
    let mut host = live_host(true);
    frame(&mut host, 100);
    host.transport_apply(TransportCommand::SeekTo(900));
    host.transport_apply(TransportCommand::PlayPause);
    frame(&mut host, 16);
    let live = host.preview.as_ref().expect("live session");
    let painted = host.preview_paint_session().expect("paint session");
    assert!(
        !std::ptr::eq(painted, live),
        "Review paints its own session"
    );

    let hero_opacity = |session: &crate::preview::PreviewSession| {
        session
            .sampled_scene()
            .active_page()
            .and_then(|page| page.find("hero"))
            .map(|hero| hero.opacity)
            .expect("hero")
    };
    assert!((hero_opacity(painted) - 0.9).abs() < 0.01);
    assert!(
        hero_opacity(live) < 0.5,
        "Live was not driven to the playhead"
    );

    let mut backend = RecordingBackend::default();
    host.paint_device_frame(&mut backend, CANVAS);
    assert!(
        backend
            .composite_alphas
            .iter()
            .any(|alpha| (alpha - 0.9).abs() < 0.01),
        "the device frame painted the review frame: {:?}",
        backend.composite_alphas
    );
}

#[test]
fn back_in_live_the_live_session_paints_again() {
    let mut host = live_host(true);
    host.transport_apply(TransportCommand::SeekTo(900));
    frame(&mut host, 16);
    host.transport_apply(TransportCommand::Live);
    let live = host.preview.as_ref().expect("live session");
    assert!(std::ptr::eq(host.preview_paint_session().unwrap(), live));
}

/// Paint the whole editor to a raster surface and read the pixel at `point`.
fn full_frame_pixel(host: &mut WidgetHostNative, point: Point2D) -> [u8; 4] {
    use crate::backend::{NativeBackend, NativeFrameBackend};
    let (width, height) = (1000_i32, 700_i32);
    let mut surface =
        skia_safe::surfaces::raster_n32_premul((width, height)).expect("raster surface");
    let mut backend = NativeBackend::with_dpi(1.0);
    {
        let mut frame = NativeFrameBackend::new(&mut backend, surface.canvas());
        host.paint(&mut frame, width as f32, height as f32);
    }
    let stride = width as usize * 4;
    let mut pixels = vec![0u8; stride * height as usize];
    let info = skia_safe::ImageInfo::new(
        (width, height),
        skia_safe::ColorType::RGBA8888,
        skia_safe::AlphaType::Premul,
        None,
    );
    assert!(surface.read_pixels(&info, &mut pixels, stride, (0, 0)));
    let offset = point.y as usize * stride + point.x as usize * 4;
    [
        pixels[offset],
        pixels[offset + 1],
        pixels[offset + 2],
        pixels[offset + 3],
    ]
}

#[test]
fn the_editor_paint_pass_draws_the_bar_and_builds_the_review_session() {
    static PAINT_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = PAINT_LOCK.lock().unwrap_or_else(|error| error.into_inner());

    let mut animated = live_host(true);
    animated.transport_sync_strips();
    let canvas = animated.preview_canvas_rect(1000.0, 700.0);
    // The middle of the ruler track: painted by the bar and by nothing else.
    let track = animated
        .with_transport_view(|view| view.layout(canvas).expect("bar fits").track)
        .expect("bar visible");
    let inside = Point2D::new(
        track.origin.x + track.size.x * 0.75,
        track.origin.y + track.size.y / 2.0,
    );

    let mut still = live_host(false);
    let with_bar = full_frame_pixel(&mut animated, inside);
    let without_bar = full_frame_pixel(&mut still, inside);
    assert_ne!(
        with_bar, without_bar,
        "the ruler is painted over the canvas"
    );

    // Pausing only changes the state; the paint pass builds the session.
    animated.transport_apply(TransportCommand::PlayPause);
    assert!(animated.preview_transport.review().is_none());
    full_frame_pixel(&mut animated, inside);
    assert!(animated.preview_transport.review().is_some());
}
