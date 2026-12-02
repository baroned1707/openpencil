//! A keyframe track missing its first stop is completed from the node's own
//! colour. The node's opacity is already baked into the scene colour, so the
//! completed stop must not apply it a second time.

use std::collections::BTreeMap;

use jian_ops_schema::motion::MotionPreference;
use op_editor_ui::layout_scene::SceneNode;
use op_editor_ui::Color;

use crate::motion_sample::sample_motion_scene;
use crate::session::test_measure;

const SAMPLE_TIMES_MS: [u64; 6] = [0, 100, 250, 400, 600, 1000];
const ALPHA_TOLERANCE: f32 = 0.02;

/// A half-opaque red rectangle whose `property` track has no stop at offset 0
/// (the opacity track pins the first keyframe and leaves opacity at 0.5).
fn document(property: &str) -> jian_ops_schema::PenDocument {
    let paint = if property == "stroke" {
        r##""stroke":{"fill":[{"type":"solid","color":"#ff0000"}],"thickness":4},
             "fill":[{"type":"solid","color":"#00ff00"}],"##
    } else {
        r##""fill":[{"type":"solid","color":"#ff0000"}],"##
    };
    let source = format!(
        r##"{{
        "version":"1.1","formatVersion":"1.1",
        "children":[{{"type":"frame","id":"page","width":400,"height":400,"children":[
            {{"type":"rectangle","id":"subject","x":100,"y":100,"width":100,"height":100,
             "opacity":0.5,{paint}
             "animations":[{{"trigger":"mount","durationMs":1000,"easing":"linear","keyframes":[
                {{"offset":0,"values":{{"opacity":0.5}}}},
                {{"offset":0.5,"values":{{"{property}":"#0000ff"}}}},
                {{"offset":1,"values":{{"{property}":"#0000ff"}}}}]}}]}}
        ]}}]
    }}"##
    );
    jian_ops_schema::load_str(&source).expect("fixture").value
}

fn subject_at(doc: &jian_ops_schema::PenDocument, at_ms: u64) -> SceneNode {
    sample_motion_scene(
        doc,
        (400.0, 400.0),
        &BTreeMap::new(),
        0,
        false,
        test_measure(),
        MotionPreference::Full,
        at_ms,
    )
    .expect("sampled scene")
    .active_page()
    .and_then(|page| page.find("subject"))
    .cloned()
    .expect("subject")
}

fn assert_alpha_stays_half_and_colour_moves(property: &str, colour_of: fn(&SceneNode) -> Color) {
    let doc = document(property);
    let samples: Vec<(u64, Color)> = SAMPLE_TIMES_MS
        .iter()
        .map(|&at_ms| (at_ms, colour_of(&subject_at(&doc, at_ms))))
        .collect();
    let alphas: Vec<(u64, f32)> = samples.iter().map(|(at, c)| (*at, c.a)).collect();
    for (at_ms, alpha) in &alphas {
        assert!(
            (alpha - 0.5).abs() <= ALPHA_TOLERANCE,
            "{property} alpha at {at_ms} ms is {alpha}, alphas {alphas:?}"
        );
    }
    let colour_at = |at_ms: u64| samples.iter().find(|(at, _)| *at == at_ms).unwrap().1;
    let (early, late) = (colour_at(100), colour_at(400));
    assert!(late.r < early.r, "red must fall: {early:?} -> {late:?}");
    assert!(late.b > early.b, "blue must rise: {early:?} -> {late:?}");
}

#[test]
fn fill_alpha_stays_at_the_node_opacity_while_its_start_is_completed() {
    assert_alpha_stays_half_and_colour_moves("fill", |node| node.fill.expect("fill"));
}

#[test]
fn stroke_alpha_stays_at_the_node_opacity_while_its_start_is_completed() {
    assert_alpha_stays_half_and_colour_moves("stroke", |node| node.stroke.expect("stroke").color);
}
