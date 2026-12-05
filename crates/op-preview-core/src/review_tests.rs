use super::*;
use crate::test_measure;
use crate::{sample_motion_scene, MotionPreference};
use op_editor_ui::layout_scene::{LayoutScene, SceneNode};
use op_editor_ui::{Color, ImageDrawMode, Point2D, Rect, RenderBackend, TextLayout};
use std::collections::BTreeMap;

const CANVAS: (f32, f32) = (400.0, 400.0);

/// Same fixture shape as `motion_sample_tests.rs` (its helpers are private to
/// that file): a rectangle with a mount fade + fill animation and a plain one.
fn animated_document() -> jian_ops_schema::PenDocument {
    load(serde_json::json!({
        "version":"1.1","formatVersion":"1.1",
        "children":[{"type":"frame","id":"page","width":400,"height":400,"children":[
            {"type":"rectangle","id":"hero","x":10,"y":10,"width":100,"height":100,
             "opacity":1,"fill":[{"type":"solid","color":"#000000"}],
             "animations":[{"trigger":"mount","durationMs":100,"easing":"linear","keyframes":[
                {"offset":0,"values":{"opacity":0,"fill":"#000000"}},
                {"offset":1,"values":{"opacity":1,"fill":"#ffffff"}}]}]},
            {"type":"rectangle","id":"plain","x":10,"y":150,"width":50,"height":50,"opacity":0.4}
        ]}]
    }))
}

fn static_document() -> jian_ops_schema::PenDocument {
    load(serde_json::json!({
        "version":"1.1","formatVersion":"1.1",
        "children":[{"type":"frame","id":"page","width":400,"height":400,"children":[
            {"type":"rectangle","id":"plain","x":10,"y":150,"width":50,"height":50,"opacity":0.4}
        ]}]
    }))
}

fn load(value: serde_json::Value) -> jian_ops_schema::PenDocument {
    jian_ops_schema::load_str(&value.to_string())
        .expect("fixture")
        .value
}

fn demo_document() -> jian_ops_schema::PenDocument {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../designs/animation-demo.op");
    let text = std::fs::read_to_string(&path).expect("designs/animation-demo.op");
    jian_ops_schema::load_str(&text).expect("demo loads").value
}

fn enter_with(
    doc: &jian_ops_schema::PenDocument,
    presenting: bool,
    host_motion: MotionPreference,
) -> PreviewSession {
    PreviewSession::enter_with_host_motion_preference(
        doc,
        CANVAS,
        &BTreeMap::new(),
        0,
        false,
        presenting,
        test_measure(),
        op_preview_contracts::PreviewHostCapabilities::none(),
        host_motion,
        0,
    )
    .expect("enter")
}

/// A Live session that is already `far_ms` into its animation.
fn live_session(doc: &jian_ops_schema::PenDocument, far_ms: u64) -> PreviewSession {
    let mut live = enter_with(doc, false, MotionPreference::Full);
    live.begin_lifecycle(0);
    live.pump(far_ms);
    live
}

fn sample(doc: &jian_ops_schema::PenDocument, host: MotionPreference, at_ms: u64) -> LayoutScene {
    sample_motion_scene(
        doc,
        CANVAS,
        &BTreeMap::new(),
        0,
        false,
        test_measure(),
        host,
        at_ms,
    )
    .expect("sampled scene")
}

fn node(scene: &LayoutScene, id: &str) -> SceneNode {
    scene
        .active_page()
        .and_then(|page| page.find(id))
        .cloned()
        .expect("node")
}

fn root_ids(scene: &LayoutScene) -> Vec<String> {
    scene
        .active_page()
        .expect("page")
        .children
        .iter()
        .map(|root| root.id.clone())
        .collect()
}

#[test]
fn the_review_frame_equals_the_sampled_frame_for_the_demo() {
    let doc = demo_document();
    // The receiver is a Live session far past every animation: the review
    // frame must not inherit its clock.
    let live = live_session(&doc, 5_000);
    for at_ms in [0, 400, 1200, 2200] {
        let review = live.review_at(at_ms).expect("review");
        let reviewed = review.sampled_scene();
        let sampled = sample(&doc, MotionPreference::Full, at_ms);
        assert_eq!(reviewed, sampled, "frame differs at {at_ms} ms");
        for id in ["title", "card-1", "spinner"] {
            let (r, s) = (node(&reviewed, id), node(&sampled, id));
            assert_eq!(
                r.effective_opacity(),
                s.effective_opacity(),
                "{id} opacity at {at_ms}"
            );
            assert_eq!(r.fill, s.fill, "{id} fill at {at_ms}");
            assert_eq!(r.rotation, s.rotation, "{id} rotation at {at_ms}");
        }
    }
    // The comparison is not vacuous: the demo really moves between 0 and 1200.
    let at = |ms| live.review_at(ms).unwrap().sampled_scene();
    assert!(node(&at(0), "title").effective_opacity() < 0.01);
    assert!(node(&at(1200), "title").effective_opacity() > 0.5);
}

#[test]
fn review_at_leaves_the_receiver_unchanged() {
    let doc = demo_document();
    let live = live_session(&doc, 700);
    let before = (
        live.sampled_scene(),
        live.last_now_ms,
        live.next_wake_deadline_ms(),
        live.trace_entries().len(),
        live.debug.is_paused(),
    );
    let _review = live.review_at(1200).expect("review");
    let after = (
        live.sampled_scene(),
        live.last_now_ms,
        live.next_wake_deadline_ms(),
        live.trace_entries().len(),
        live.debug.is_paused(),
    );
    assert_eq!(before, after);
    assert!(!after.4, "the receiver must not be paused");
}

#[test]
fn advancing_a_review_session_equals_rebuilding_it_at_the_new_time() {
    let doc = demo_document();
    let live = live_session(&doc, 300);
    let mut review = live.review_at(0).expect("review");
    // Several forward steps, as one playing Review frame at a time would do.
    for at_ms in [100, 400, 1200, 1500, 2200] {
        review.review_advance_to(at_ms);
        let rebuilt = live.review_at(at_ms).expect("rebuilt").sampled_scene();
        assert_eq!(
            review.sampled_scene(),
            rebuilt,
            "frame differs at {at_ms} ms"
        );
        assert!(review.debug.is_paused(), "stays frozen after {at_ms} ms");
    }
}

#[test]
fn advancing_to_an_earlier_time_keeps_the_later_frame() {
    let doc = demo_document();
    let live = live_session(&doc, 300);
    let mut review = live.review_at(1200).expect("review");
    let frame = review.sampled_scene();
    review.review_advance_to(400);
    assert_eq!(review.sampled_scene(), frame);
}

#[test]
fn going_backward_gives_the_same_frame_at_zero() {
    let doc = demo_document();
    let live = live_session(&doc, 300);
    let first = live.review_at(0).unwrap().sampled_scene();
    let middle = live.review_at(1200).unwrap().sampled_scene();
    let again = live.review_at(0).unwrap().sampled_scene();
    assert_eq!(first, again);
    assert_ne!(first, middle, "the middle frame must differ");
}

#[test]
fn a_document_without_animations_reviews_as_the_static_scene() {
    let doc = static_document();
    let live = enter_with(&doc, false, MotionPreference::Full);
    let fresh = enter_with(&doc, false, MotionPreference::Full);
    for at_ms in [0, 500] {
        let review = live.review_at(at_ms).expect("review");
        assert_eq!(review.scene, fresh.scene, "scene at {at_ms}");
        assert_eq!(review.sampled_scene(), fresh.sampled_scene());
    }
}

#[test]
fn the_review_session_is_frozen_but_still_paints_its_frame() {
    let doc = animated_document();
    let live = enter_with(&doc, false, MotionPreference::Full);
    let mut review = live.review_at(50).expect("review");
    let frozen = review.sampled_scene();
    review.pump(50 + 10_000);
    review.set_now_ms(50 + 20_000);
    assert_eq!(
        review.sampled_scene(),
        frozen,
        "a paused session ignores time"
    );
    assert_eq!(review.next_wake_deadline_ms(), None);

    // The host paints a paused review session with the device-frame path and
    // gets the t = 50 frame, identical to a Live session pumped to 50.
    let reference = live_session(&doc, 50);
    let painted = paint(&review);
    assert_eq!(painted, paint(&reference));
    assert_ne!(
        painted,
        paint(&live.review_at(0).unwrap()),
        "t = 0 must differ"
    );
    assert_ne!(
        painted,
        paint(&live.review_at(100).unwrap()),
        "t = 100 must differ"
    );
    assert!(!painted.is_empty(), "something must be painted");
}

#[test]
fn the_host_motion_preference_is_reused_from_the_seed() {
    let doc = animated_document();
    let live = enter_with(&doc, false, MotionPreference::Reduced);
    let start = node(&live.review_at(0).unwrap().sampled_scene(), "hero");
    let middle = node(&live.review_at(50).unwrap().sampled_scene(), "hero");
    assert_eq!(
        start.effective_opacity(),
        middle.effective_opacity(),
        "reduced motion is a stable state"
    );
    let sampled = node(&sample(&doc, MotionPreference::Reduced, 50), "hero");
    assert_eq!(middle.effective_opacity(), sampled.effective_opacity());
}

/// The one visible difference from `sample_motion_scene`: it always enters with
/// `presenting = false`, which projects authored screens into App Mode (entry
/// screen only). `review_at` follows the seed, so a presenting (slideshow)
/// session keeps every board, exactly as Live shows it.
#[test]
fn presenting_is_taken_from_the_seed_not_forced_off() {
    let doc = load(serde_json::from_str(crate::tests_app_mode::TWO_SCREEN_DOC_JSON).unwrap());
    let presenting = enter_with(&doc, true, MotionPreference::Full);
    let reviewed = presenting.review_at(0).expect("review").sampled_scene();
    assert_eq!(root_ids(&reviewed), ["home", "detail"]);
    let sampled = sample(&doc, MotionPreference::Full, 0);
    assert_eq!(root_ids(&sampled), ["home"], "the sampler projects screens");

    let live = enter_with(&doc, false, MotionPreference::Full);
    let reviewed = live.review_at(0).expect("review").sampled_scene();
    assert_eq!(root_ids(&reviewed), root_ids(&sampled));
}

/// Records every drawing call as text so two paints can be compared.
#[derive(Default)]
struct RecordingBackend {
    calls: Vec<String>,
}

impl RenderBackend for RecordingBackend {
    fn begin_frame(&mut self) {}
    fn end_frame(&mut self) {}
    fn fill_rect(&mut self, rect: Rect, color: Color) {
        self.calls.push(format!("fill_rect {rect:?} {color:?}"));
    }
    fn stroke_rect(&mut self, rect: Rect, color: Color, width: f32) {
        self.calls
            .push(format!("stroke_rect {rect:?} {color:?} {width}"));
    }
    fn draw_text(&mut self, _: &TextLayout, at: Point2D) {
        self.calls.push(format!("draw_text {at:?}"));
    }
    fn clip_rect(&mut self, rect: Rect) {
        self.calls.push(format!("clip_rect {rect:?}"));
    }
    fn save(&mut self) {}
    fn restore(&mut self) {}
    fn translate(&mut self, _: Point2D) {}
    fn scale(&mut self, _: Point2D, _: Point2D) {}
    fn stroke_line(&mut self, from: Point2D, to: Point2D, color: Color, width: f32) {
        self.calls
            .push(format!("stroke_line {from:?} {to:?} {color:?} {width}"));
    }
    fn fill_round_rect(&mut self, rect: Rect, radius: f32, color: Color) {
        self.calls
            .push(format!("fill_round_rect {rect:?} {radius} {color:?}"));
    }
    fn stroke_round_rect(&mut self, rect: Rect, radius: f32, color: Color, width: f32) {
        self.calls.push(format!(
            "stroke_round_rect {rect:?} {radius} {color:?} {width}"
        ));
    }
    fn stroke_svg_path(&mut self, _: &str, _: Point2D, _: f32, _: Color, _: f32) {}
    fn draw_image(&mut self, _: Rect, _: u64, _: &[u8]) {}
    fn draw_image_with_mode(&mut self, _: Rect, _: u64, _: &[u8], _: ImageDrawMode) {}
    fn resize(&mut self, _: u32, _: u32) {}
    fn dpi_scale(&self) -> f32 {
        1.0
    }
}

/// Paints through the host's device-frame entry point.
fn paint(session: &PreviewSession) -> Vec<String> {
    let (root_id, _) = session.framed_root().expect("framed root");
    let clip = Rect {
        origin: Point2D::new(0.0, 0.0),
        size: Point2D::new(400.0, 400.0),
    };
    let mut backend = RecordingBackend::default();
    session.paint_framed_animated(
        &mut backend,
        &root_id,
        clip,
        Point2D::new(0.0, 0.0),
        1.0,
        None,
        None,
        50,
    );
    backend.calls
}

/// Timing for choosing a coalescing policy: `PreviewSession::enter` and
/// `review_at(1000)` on synthetic documents of growing size. Run with
/// `cargo test --release -p op-preview-core -- --ignored --nocapture review_timing`.
#[test]
#[ignore = "measurement, not a regression test"]
fn review_timing_on_large_documents() {
    const NODES_PER_FRAME: usize = 45;
    const RUNS: usize = 3;
    println!("nodes_requested nodes_actual run enter_ms review_at_1000_ms");
    for requested in [1_000_usize, 10_000, 30_000] {
        let doc = synthetic_document(requested.div_ceil(NODES_PER_FRAME));
        let actual = count_nodes(&doc);
        for run in 1..=RUNS {
            let started = std::time::Instant::now();
            let live = enter_with(&doc, false, MotionPreference::Full);
            let enter_ms = started.elapsed().as_secs_f64() * 1000.0;
            let started = std::time::Instant::now();
            let review = live.review_at(1_000).expect("review");
            let review_ms = started.elapsed().as_secs_f64() * 1000.0;
            drop(review);
            println!("{requested} {actual} {run} {enter_ms:.1} {review_ms:.1}");
        }
    }
}

/// `frames` top-level frames of 1 + 44 leaves (alternating text and rectangle),
/// four rectangles of the first frame carry a mount fade.
fn synthetic_document(frames: usize) -> jian_ops_schema::PenDocument {
    let fade = serde_json::json!([{"trigger":"mount","durationMs":800,"easing":"linear",
        "keyframes":[{"offset":0,"values":{"opacity":0}},{"offset":1,"values":{"opacity":1}}]}]);
    let frame = |frame_index: usize| {
        let children: Vec<serde_json::Value> = (0..44)
            .map(|leaf| {
                let id = format!("n{frame_index}-{leaf}");
                let (x, y) = (
                    10.0 + (leaf % 4) as f32 * 90.0,
                    10.0 + (leaf / 4) as f32 * 40.0,
                );
                if leaf % 2 == 0 {
                    serde_json::json!({"type":"text","id":id,"x":x,"y":y,"width":80,"height":20,
                        "content":"Synthetic text","fontSize":14})
                } else {
                    let mut rect = serde_json::json!({"type":"rectangle","id":id,"x":x,"y":y,
                        "width":80,"height":30,"fill":[{"type":"solid","color":"#336699"}]});
                    if frame_index == 0 && leaf < 8 {
                        rect["animations"] = fade.clone();
                    }
                    rect
                }
            })
            .collect();
        serde_json::json!({"type":"frame","id":format!("f{frame_index}"),
            "x":(frame_index as f32) * 420.0,"y":0,"width":400,"height":480,"children":children})
    };
    load(serde_json::json!({
        "version":"1.1","formatVersion":"1.1",
        "children": (0..frames).map(frame).collect::<Vec<_>>()
    }))
}

fn count_nodes(doc: &jian_ops_schema::PenDocument) -> usize {
    fn walk(value: &serde_json::Value) -> usize {
        1 + value["children"]
            .as_array()
            .map_or(0, |kids| kids.iter().map(walk).sum())
    }
    let value = serde_json::to_value(doc).expect("serialize");
    value["children"]
        .as_array()
        .map_or(0, |kids| kids.iter().map(walk).sum())
}

#[test]
fn lifecycle_elapsed_counts_from_the_clock_at_which_the_lifecycle_began() {
    let doc = animated_document();
    let mut live = enter_with(&doc, false, MotionPreference::Full);
    // Before the lifecycle begins nothing has elapsed, whatever the clock says.
    live.set_now_ms(600_000);
    assert_eq!(live.lifecycle_elapsed_ms(), 0);
    live.begin_lifecycle(600_000);
    assert_eq!(live.lifecycle_elapsed_ms(), 0);
    live.set_now_ms(600_230);
    assert_eq!(live.lifecycle_elapsed_ms(), 230);
    // A review session starts its lifecycle at 0, so it reports its own time.
    let review = live.review_at(150).expect("review");
    assert_eq!(review.lifecycle_elapsed_ms(), 150);
}
