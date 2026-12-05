//! A motion / binding write of `opacity` must fade the node, its text and its
//! whole subtree exactly once.
//!
//! Background: the scene builder bakes the authored opacity into the node's own
//! direct paint (`fill`, `stroke`, text runs, gradient / shader alpha, shadows)
//! and keeps `composite_opacity` only for an isolated group. A later write to
//! `node.opacity` alone therefore dimmed fills and images but not text runs or
//! children.
//!
//! "Effective opacity" below is what the painter applies to one draw call: the
//! alpha of the colour handed to the backend multiplied by the opacity of every
//! composite layer open around it. The `Capture` backend measures exactly that
//! on the production paint path; the scene-field assertions state the same
//! formula on the data (`composite_opacity` of the node and its ancestors times
//! the node's own colour alpha).

use super::*;
use crate::test_measure;
use op_editor_ui::layout_scene::{LayoutScene, SceneNode};
use op_editor_ui::widgets::{paint_scene_page, PaintCx};
use op_editor_ui::{Color, ImageBlendMode, Point2D, Rect, RenderBackend, TextLayout};
use std::collections::BTreeMap;

const TOLERANCE: f32 = 0.01;

// A node held at opacity 0 fades through its composite layer, which the
// painter skips: nothing is drawn, which is as invisible as alpha 0. The
// painted-alpha checks below therefore accept an empty capture at level 0.

/// Records the effective alpha of every fill and text draw: colour alpha times
/// the product of the open composite layers. `save` frames count as 1.0 so
/// every `restore` pops exactly one entry.
#[derive(Default)]
struct Capture {
    layers: Vec<f32>,
    fills: Vec<f32>,
    texts: Vec<(String, f32)>,
}

impl Capture {
    fn layer_alpha(&self) -> f32 {
        self.layers.iter().product()
    }
}

impl RenderBackend for Capture {
    fn begin_frame(&mut self) {}
    fn end_frame(&mut self) {}
    fn fill_rect(&mut self, _: Rect, color: Color) {
        self.fills.push(color.a * self.layer_alpha());
    }
    fn stroke_rect(&mut self, _: Rect, _: Color, _: f32) {}
    fn draw_text(&mut self, layout: &TextLayout, _: Point2D) {
        let alpha = self.layer_alpha();
        for run in layout.runs() {
            self.texts.push((
                run.content.clone(),
                f32::from(run.color.a()) / 255.0 * alpha,
            ));
        }
    }
    fn clip_rect(&mut self, _: Rect) {}
    fn save(&mut self) {
        self.layers.push(1.0);
    }
    fn push_composite_layer(&mut self, _: Rect, opacity: f32, _: ImageBlendMode) {
        self.layers.push(opacity);
    }
    fn restore(&mut self) {
        self.layers.pop();
    }
    fn translate(&mut self, _: Point2D) {}
    fn scale(&mut self, _: Point2D, _: Point2D) {}
    fn stroke_line(&mut self, _: Point2D, _: Point2D, _: Color, _: f32) {}
    fn fill_round_rect(&mut self, _: Rect, _: f32, color: Color) {
        self.fills.push(color.a * self.layer_alpha());
    }
    fn stroke_round_rect(&mut self, _: Rect, _: f32, _: Color, _: f32) {}
    fn stroke_svg_path(&mut self, _: &str, _: Point2D, _: f32, _: Color, _: f32) {}
    fn resize(&mut self, _: u32, _: u32) {}
    fn dpi_scale(&self) -> f32 {
        1.0
    }
}

fn paint(scene: &LayoutScene) -> Capture {
    let mut capture = Capture::default();
    let cull = Rect {
        origin: Point2D::new(-100.0, -100.0),
        size: Point2D::new(2000.0, 2000.0),
    };
    let page = scene.active_page().expect("active page");
    let mut cx = PaintCx {
        backend: &mut capture,
    };
    paint_scene_page(&mut cx, page, Point2D::new(0.0, 0.0), 1.0, cull);
    capture
}

/// A 400 x 400 page with `children`, each animated by a constant opacity
/// track when `opacity` is `Some`, so any sample time inside the track shows
/// exactly that value.
fn document_with(children: serde_json::Value) -> jian_ops_schema::PenDocument {
    let value = serde_json::json!({
        "version":"1.1","formatVersion":"1.1",
        "children":[{"type":"frame","id":"page","width":400,"height":400,
                     "layout":"none","children":children}]
    });
    jian_ops_schema::load_str(&value.to_string())
        .expect("fixture")
        .value
}

fn hold_opacity(value: f32) -> serde_json::Value {
    serde_json::json!([{"trigger":"mount","durationMs":100,"easing":"linear",
        "keyframes":[{"offset":0,"values":{"opacity":value}},
                     {"offset":1,"values":{"opacity":value}}]}])
}

fn sample(document: &jian_ops_schema::PenDocument, at_ms: u64) -> LayoutScene {
    sample_motion_scene(
        document,
        (400.0, 400.0),
        &BTreeMap::new(),
        0,
        false,
        test_measure(),
        MotionPreference::Full,
        at_ms,
    )
    .expect("sampled scene")
}

fn find<'a>(scene: &'a LayoutScene, id: &str) -> &'a SceneNode {
    scene
        .active_page()
        .and_then(|page| page.find(id))
        .expect("node")
}

/// Product of `composite_opacity` over the node and all of its ancestors.
fn layer_chain_opacity(scene: &LayoutScene, id: &str) -> f32 {
    fn walk(node: &SceneNode, id: &str, so_far: f32) -> Option<f32> {
        let here = so_far * node.composite_opacity;
        if node.id == id {
            return Some(here);
        }
        node.children.iter().find_map(|child| walk(child, id, here))
    }
    scene
        .active_page()
        .and_then(|page| page.children.iter().find_map(|root| walk(root, id, 1.0)))
        .expect("node in page")
}

fn assert_close(actual: f32, expected: f32, what: &str) {
    assert!(
        (actual - expected).abs() <= TOLERANCE,
        "{what}: expected {expected}, got {actual}"
    );
}

const LEVELS: [f32; 3] = [0.0, 0.5, 1.0];

#[test]
fn a_text_node_fades_to_the_animated_opacity() {
    for level in LEVELS {
        let document = document_with(serde_json::json!([
            {"type":"text","id":"label","x":10,"y":10,"width":200,"height":30,
             "content":"Hello","fontSize":20,
             "fill":[{"type":"solid","color":"#112233"}],
             "animations": hold_opacity(level)}
        ]));
        let scene = sample(&document, 50);
        let label = find(&scene, "label");
        assert_close(label.effective_opacity(), level, "text effective opacity");
        assert_close(
            label.fill.expect("text colour").a * layer_chain_opacity(&scene, "label"),
            level,
            "text colour alpha x layers",
        );
        let painted = paint(&scene);
        let hello: Vec<f32> = painted
            .texts
            .iter()
            .filter(|(content, _)| content == "Hello")
            .map(|(_, alpha)| *alpha)
            .collect();
        assert!(
            level == 0.0 || !hello.is_empty(),
            "text is painted at {level}"
        );
        for alpha in hello {
            assert_close(alpha, level, "painted text alpha");
        }
    }
}

#[test]
fn a_leaf_rectangle_with_a_fill_fades_once_not_squared() {
    for level in LEVELS {
        let document = document_with(serde_json::json!([
            {"type":"rectangle","id":"box","x":10,"y":10,"width":100,"height":100,
             "fill":[{"type":"solid","color":"#336699"}],
             "animations": hold_opacity(level)}
        ]));
        let scene = sample(&document, 50);
        assert_close(
            find(&scene, "box").effective_opacity(),
            level,
            "rectangle effective opacity",
        );
        let painted = paint(&scene);
        assert!(
            level == 0.0 || !painted.fills.is_empty(),
            "the rectangle paints a fill"
        );
        for alpha in painted.fills {
            assert_close(alpha, level, "painted fill alpha");
        }
    }
}

#[test]
fn a_gradient_filled_rectangle_fades_once() {
    for level in LEVELS {
        let document = document_with(serde_json::json!([
            {"type":"rectangle","id":"box","x":10,"y":10,"width":100,"height":100,
             "fill":[{"type":"linear_gradient","angle":90,"stops":[
                {"color":"#ff0000","offset":0},{"color":"#0000ff","offset":1}]}],
             "animations": hold_opacity(level)}
        ]));
        let scene = sample(&document, 50);
        let painted = paint(&scene);
        assert!(
            level == 0.0 || !painted.fills.is_empty(),
            "the gradient paints something"
        );
        for alpha in painted.fills {
            assert_close(alpha, level, "painted gradient alpha");
        }
    }
}

#[test]
fn a_frame_fades_its_own_fill_and_its_text_child_together() {
    for level in LEVELS {
        let document = document_with(serde_json::json!([
            {"type":"frame","id":"card","x":10,"y":10,"width":200,"height":100,
             "layout":"none",
             "fill":[{"type":"solid","color":"#17172A"}],
             "animations": hold_opacity(level),
             "children":[
                {"type":"text","id":"card-text","x":10,"y":10,"width":150,"height":30,
                 "content":"Inside","fontSize":18,
                 "fill":[{"type":"solid","color":"#ffffff"}]}]}
        ]));
        let scene = sample(&document, 50);
        assert_close(
            find(&scene, "card").effective_opacity(),
            level,
            "frame effective opacity",
        );
        let child = find(&scene, "card-text");
        assert_close(
            child.fill.expect("child colour").a * layer_chain_opacity(&scene, "card-text"),
            level,
            "child colour alpha x layers",
        );
        let painted = paint(&scene);
        assert!(
            level == 0.0 || !painted.fills.is_empty(),
            "the frame paints its fill"
        );
        for alpha in &painted.fills {
            assert_close(*alpha, level, "painted frame fill alpha");
        }
        let inside: Vec<f32> = painted
            .texts
            .iter()
            .filter(|(content, _)| content == "Inside")
            .map(|(_, alpha)| *alpha)
            .collect();
        assert!(
            level == 0.0 || !inside.is_empty(),
            "the child text is painted at {level}"
        );
        for alpha in inside {
            assert_close(alpha, level, "painted child text alpha");
        }
    }
}

#[test]
fn nested_descendants_fade_once_through_their_parents_layer() {
    let document = document_with(serde_json::json!([
        {"type":"frame","id":"outer","x":0,"y":0,"width":300,"height":200,"layout":"none",
         "animations": hold_opacity(0.5),
         "children":[
            {"type":"frame","id":"inner","x":10,"y":10,"width":200,"height":100,"layout":"none",
             "children":[
                {"type":"text","id":"deep","x":5,"y":5,"width":100,"height":24,
                 "content":"Deep","fontSize":16,
                 "fill":[{"type":"solid","color":"#000000"}]}]}]}
    ]));
    let painted = paint(&sample(&document, 50));
    let deep: Vec<f32> = painted
        .texts
        .iter()
        .filter(|(content, _)| content == "Deep")
        .map(|(_, alpha)| *alpha)
        .collect();
    assert!(!deep.is_empty());
    for alpha in deep {
        assert_close(alpha, 0.5, "grandchild text alpha");
    }
}

#[test]
fn opacity_replaces_the_authored_value_on_a_frame() {
    // Keyframes are absolute: a frame authored at 0.4 animated to 1 is fully
    // opaque, with its child, not 0.4.
    let document = document_with(serde_json::json!([
        {"type":"frame","id":"card","x":10,"y":10,"width":200,"height":100,"layout":"none",
         "opacity":0.4,
         "fill":[{"type":"solid","color":"#17172A"}],
         "animations": hold_opacity(1.0),
         "children":[
            {"type":"text","id":"card-text","x":10,"y":10,"width":150,"height":30,
             "content":"Inside","fontSize":18,
             "fill":[{"type":"solid","color":"#ffffff"}]}]}
    ]));
    let painted = paint(&sample(&document, 50));
    for alpha in &painted.fills {
        assert_close(*alpha, 1.0, "frame fill replaces the authored 0.4");
    }
    for (_, alpha) in painted.texts.iter().filter(|(c, _)| c == "Inside") {
        assert_close(*alpha, 1.0, "child text replaces the authored 0.4");
    }
}

#[test]
fn opacity_replaces_the_authored_value_on_a_text_leaf() {
    // Authored 0.4 baked into the text colour is undone when the keyframe says
    // 0.8: the result is 0.8, not 0.4 x 0.8 and not 0.4.
    let document = document_with(serde_json::json!([
        {"type":"text","id":"label","x":10,"y":10,"width":200,"height":30,
         "content":"Hello","fontSize":20,"opacity":0.4,
         "fill":[{"type":"solid","color":"#112233"}],
         "animations": hold_opacity(0.8)}
    ]));
    let painted = paint(&sample(&document, 50));
    let hello: Vec<f32> = painted
        .texts
        .iter()
        .filter(|(content, _)| content == "Hello")
        .map(|(_, alpha)| *alpha)
        .collect();
    assert!(!hello.is_empty());
    for alpha in hello {
        assert_close(alpha, 0.8, "text alpha replaces the authored 0.4");
    }
}

#[test]
fn a_leaf_authored_at_zero_fades_in_with_its_text() {
    // Used to be a documented limit: the scene builder baked the authored 0
    // into a leaf's text colour, so a later animation to 1 could not bring the
    // text back. Jian now isolates such a leaf (opacity 0 sits on its
    // composite layer, the paint keeps full alpha) and rebakes a leaf's paint
    // when motion changes its opacity (jian 39864a6, b379d02), so the text
    // fades in like a frame authored at 0 does.
    let leaf = document_with(serde_json::json!([
        {"type":"text","id":"label","x":10,"y":10,"width":200,"height":30,
         "content":"Hello","fontSize":20,"opacity":0,
         "fill":[{"type":"solid","color":"#112233"}],
         "animations": hold_opacity(1.0)}
    ]));
    let painted = paint(&sample(&leaf, 50));
    let hello = text_alphas(&painted, "Hello");
    assert!(!hello.is_empty(), "the text is painted once it fades in");
    for alpha in hello {
        assert_close(alpha, 1.0, "an authored-0 leaf fades in with its text");
    }

    let frame = document_with(serde_json::json!([
        {"type":"frame","id":"card","x":10,"y":10,"width":200,"height":100,"layout":"none",
         "opacity":0,
         "animations": hold_opacity(1.0),
         "children":[
            {"type":"text","id":"card-text","x":10,"y":10,"width":150,"height":30,
             "content":"Inside","fontSize":18,
             "fill":[{"type":"solid","color":"#ffffff"}]}]}
    ]));
    let painted = paint(&sample(&frame, 50));
    let inside: Vec<f32> = painted
        .texts
        .iter()
        .filter(|(content, _)| content == "Inside")
        .map(|(_, alpha)| *alpha)
        .collect();
    assert!(!inside.is_empty());
    for alpha in inside {
        assert_close(alpha, 1.0, "a frame authored at 0 fades in with its child");
    }
}

#[test]
fn overlapping_children_fade_one_by_one_not_as_a_group() {
    // DOCUMENTED BEHAVIOUR. Each direct child carries the fade in its own
    // composite layer, so two overlapping children are each painted at 0.5.
    // Where they overlap, the one below shows through the one above more than a
    // true group fade would (which composes the pair first). At 0 and 1 both
    // models are identical.
    let document = document_with(serde_json::json!([
        {"type":"frame","id":"group","x":0,"y":0,"width":200,"height":200,"layout":"none",
         "animations": hold_opacity(0.5),
         "children":[
            {"type":"rectangle","id":"below","x":10,"y":10,"width":100,"height":100,
             "fill":[{"type":"solid","color":"#ff0000"}]},
            {"type":"rectangle","id":"above","x":60,"y":60,"width":100,"height":100,
             "fill":[{"type":"solid","color":"#0000ff"}]}]}
    ]));
    let scene = sample(&document, 50);
    assert_close(
        layer_chain_opacity(&scene, "below"),
        0.5,
        "below layer chain",
    );
    assert_close(
        layer_chain_opacity(&scene, "above"),
        0.5,
        "above layer chain",
    );
    let painted = paint(&scene);
    assert!(painted.fills.len() >= 2, "both rectangles paint");
    for alpha in painted.fills {
        assert_close(alpha, 0.5, "each overlapping child at 0.5");
    }
}

fn demo_document() -> jian_ops_schema::PenDocument {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../designs/animation-demo.op");
    let text = std::fs::read_to_string(&path).expect("designs/animation-demo.op");
    jian_ops_schema::load_str(&text).expect("demo loads").value
}

fn text_alphas(capture: &Capture, content: &str) -> Vec<f32> {
    capture
        .texts
        .iter()
        .filter(|(painted, _)| painted == content)
        .map(|(_, alpha)| *alpha)
        .collect()
}

#[test]
fn an_animated_child_inside_an_animated_parent_multiplies_both_fades() {
    // The parent fades its subtree through the child's composite layer; the
    // child's own opacity write must not wipe that out.
    let document = document_with(serde_json::json!([
        {"type":"frame","id":"outer","x":0,"y":0,"width":300,"height":200,"layout":"none",
         "animations": hold_opacity(0.5),
         "children":[
            {"type":"text","id":"item","x":5,"y":5,"width":100,"height":24,
             "content":"Item","fontSize":16,
             "fill":[{"type":"solid","color":"#000000"}],
             "animations": hold_opacity(0.5)}]}
    ]));
    let painted = paint(&sample(&document, 50));
    let item = text_alphas(&painted, "Item");
    assert!(!item.is_empty());
    for alpha in item {
        assert_close(alpha, 0.25, "child 0.5 inside parent 0.5");
    }
}

#[test]
fn an_animated_child_under_an_unanimated_parent_is_unaffected() {
    let document = document_with(serde_json::json!([
        {"type":"frame","id":"outer","x":0,"y":0,"width":300,"height":200,"layout":"none",
         "children":[
            {"type":"text","id":"item","x":5,"y":5,"width":100,"height":24,
             "content":"Item","fontSize":16,
             "fill":[{"type":"solid","color":"#000000"}],
             "animations": hold_opacity(0.5)}]}
    ]));
    let painted = paint(&sample(&document, 50));
    for alpha in text_alphas(&painted, "Item") {
        assert_close(alpha, 0.5, "child 0.5 inside a plain parent");
    }
}

#[test]
fn a_bound_parent_opacity_composes_with_an_animated_child() {
    // Used to be a documented limit: the motion pass reset the child's own
    // layer and dropped the parent's bound fade. A text leaf now only rebakes
    // its own paint (jian 39864a6) and never touches its parent's layer, so
    // the bound parent's 0.5 and the child's animated 0.5 multiply.
    let value = serde_json::json!({
        "version":"1.1","formatVersion":"1.1",
        "state":{"fade":{"type":"number","default":0.5}},
        "children":[{"type":"frame","id":"page","width":400,"height":400,
            "layout":"none","children":[
            {"type":"frame","id":"outer","x":0,"y":0,"width":300,"height":200,
             "layout":"none","bindings":{"opacity":"$app.fade"},
             "children":[
                {"type":"text","id":"item","x":5,"y":5,"width":100,"height":24,
                 "content":"Item","fontSize":16,
                 "fill":[{"type":"solid","color":"#000000"}],
                 "animations": hold_opacity(0.5)}]}]}]
    });
    let document = jian_ops_schema::load_str(&value.to_string())
        .expect("fixture")
        .value;
    let painted = paint(&sample(&document, 50));
    let item = text_alphas(&painted, "Item");
    assert!(!item.is_empty());
    for alpha in item {
        assert_close(alpha, 0.25, "bound parent 0.5 x animated child 0.5");
    }
}

#[test]
fn colour_and_opacity_keyframes_on_one_text_do_not_overwrite_each_other() {
    // Whichever of the two tracks is applied first, the colour must carry the
    // opacity: 0.5, not the unfaded colour (1) and not 0.5 twice (0.25).
    let document = document_with(serde_json::json!([
        {"type":"text","id":"label","x":10,"y":10,"width":200,"height":30,
         "content":"Both","fontSize":20,
         "fill":[{"type":"solid","color":"#112233"}],
         "animations":[{"trigger":"mount","durationMs":100,"easing":"linear","keyframes":[
            {"offset":0,"values":{"opacity":0.5,"fill":"#ffffff"}},
            {"offset":1,"values":{"opacity":0.5,"fill":"#ffffff"}}]}]}
    ]));
    let painted = paint(&sample(&document, 50));
    let both = text_alphas(&painted, "Both");
    assert!(!both.is_empty());
    for alpha in both {
        assert_close(alpha, 0.5, "text with colour and opacity tracks");
    }
}

#[test]
fn a_bound_text_colour_written_after_the_bound_opacity_keeps_the_fade() {
    // Binding sites apply in authored-key order, so `opacity` lands before
    // `textColor` here: the colour write must carry the node's opacity instead
    // of putting the unfaded colour back.
    let value = serde_json::json!({
        "version":"1.1","formatVersion":"1.1",
        "state":{"fade":{"type":"number","default":0.5},
                 "ink":{"type":"string","default":"#ffffff"}},
        "children":[{"type":"frame","id":"page","width":400,"height":400,
            "layout":"none","children":[
            {"type":"text","id":"label","x":10,"y":10,"width":200,"height":30,
             "content":"Bound","fontSize":20,
             "fill":[{"type":"solid","color":"#112233"}],
             "bindings":{"opacity":"$app.fade","textColor":"$app.ink"}}]}]
    });
    let document = jian_ops_schema::load_str(&value.to_string())
        .expect("fixture")
        .value;
    let painted = paint(&sample(&document, 0));
    let bound = text_alphas(&painted, "Bound");
    assert!(!bound.is_empty());
    for alpha in bound {
        assert_close(alpha, 0.5, "bound text colour keeps the bound opacity");
    }
}

#[test]
fn known_limit_a_text_without_an_authored_colour_ignores_opacity() {
    // DOCUMENTED LIMIT outside the opacity write. A text with no fill has no
    // colour for the scene builder to bake opacity into, and the painter falls
    // back to its default ink at full alpha. The same node ignores an authored
    // `opacity` today, so neither a motion track nor a binding can fade it
    // until the builder or painter folds `node.opacity` into the default ink.
    // The exception is a fade to 0: it goes through the composite layer, which
    // hides the default ink too, so nothing is painted at level 0.
    for (level, authored) in [(0.0_f32, None), (0.5, None), (0.5, Some(0.2_f32))] {
        let mut label = serde_json::json!(
            {"type":"text","id":"label","x":10,"y":10,"width":200,"height":30,
             "content":"Plain","fontSize":20,
             "animations": hold_opacity(level)});
        if let Some(opacity) = authored {
            label["opacity"] = serde_json::json!(opacity);
        }
        let painted = paint(&sample(&document_with(serde_json::json!([label])), 50));
        let plain = text_alphas(&painted, "Plain");
        assert_eq!(plain.is_empty(), level == 0.0, "text painted at {level}");
        for alpha in plain {
            assert_close(alpha, 1.0, "default-ink text stays at full alpha");
        }
    }
}

#[test]
fn a_rectangle_authored_at_zero_fades_in_through_its_fill_layers() {
    // Companion of the authored-0 text test above. A shape's fill layers are
    // not baked, so the fill comes back with the node's opacity.
    let document = document_with(serde_json::json!([
        {"type":"rectangle","id":"box","x":10,"y":10,"width":100,"height":100,
         "opacity":0,"fill":[{"type":"solid","color":"#336699"}],
         "animations": hold_opacity(1.0)}
    ]));
    let painted = paint(&sample(&document, 50));
    assert!(!painted.fills.is_empty());
    for alpha in painted.fills {
        assert_close(alpha, 1.0, "fill layer of an authored-0 rectangle");
    }
}

#[test]
fn the_animation_demo_text_is_invisible_at_the_first_frame_and_visible_later() {
    let document = demo_document();
    let first = sample(&document, 0);
    // Effective text opacity = colour alpha x composite layers of the node and
    // its ancestors. `title` (delay 100 ms) and `card-1`'s text (card delay
    // 300 ms) both sit on their first keyframe, opacity 0, at t = 0.
    for id in ["title", "card-1-t", "card-1-b"] {
        let node = find(&first, id);
        let effective = node.fill.expect("text colour").a * layer_chain_opacity(&first, id);
        assert!(effective < TOLERANCE, "{id} at t = 0: {effective}");
    }
    let painted = paint(&first);
    for content in [
        "Motion you can review in Preview",
        "Mount",
        "Plays once when the screen appears.",
    ] {
        let alphas = text_alphas(&painted, content);
        for alpha in alphas {
            assert!(alpha < TOLERANCE, "{content:?} painted at {alpha} at t = 0");
        }
    }
    // Text that has no motion is untouched.
    let live = text_alphas(&painted, "Color keyframes, repeated 3 times");
    assert!(!live.is_empty(), "the static text is painted");
    for alpha in live {
        assert_close(alpha, 1.0, "static text");
    }

    // Long after the last delay + duration every animated text is fully shown,
    // identical to an unanimated paint.
    let settled = paint(&sample(&document, 5_000));
    for content in [
        "Motion you can review in Preview",
        "Mount",
        "Plays once when the screen appears.",
    ] {
        let alphas = text_alphas(&settled, content);
        assert!(!alphas.is_empty(), "{content:?} painted when settled");
        for alpha in alphas {
            assert_close(alpha, 1.0, content);
        }
    }
}
