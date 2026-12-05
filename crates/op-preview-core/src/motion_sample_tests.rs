use super::*;
use crate::test_measure;

fn document(extra: serde_json::Value) -> jian_ops_schema::PenDocument {
    let mut value = serde_json::json!({
        "version":"1.1","formatVersion":"1.1",
        "children":[{"type":"frame","id":"page","width":400,"height":400,"children":[
            {"type":"rectangle","id":"hero","x":10,"y":10,"width":100,"height":100,
             "opacity":1,"fill":[{"type":"solid","color":"#000000"}],
             "animations":[{"trigger":"mount","durationMs":100,"easing":"linear","keyframes":[
                {"offset":0,"values":{"opacity":0,"fill":"#000000"}},
                {"offset":1,"values":{"opacity":1,"fill":"#ffffff"}}]}]},
            {"type":"rectangle","id":"plain","x":10,"y":150,"width":50,"height":50,"opacity":0.4}
        ]}]
    });
    if let Some(patch) = extra.as_object() {
        value
            .as_object_mut()
            .unwrap()
            .extend(patch.iter().map(|(k, v)| (k.clone(), v.clone())));
    }
    jian_ops_schema::load_str(&value.to_string())
        .expect("fixture")
        .value
}

fn sample(doc: &jian_ops_schema::PenDocument, host: MotionPreference, at_ms: u64) -> LayoutScene {
    sample_motion_scene(
        doc,
        (400.0, 400.0),
        &BTreeMap::new(),
        0,
        false,
        test_measure(),
        host,
        at_ms,
    )
    .expect("sampled scene")
}

fn node(scene: &LayoutScene, id: &str) -> op_editor_ui::layout_scene::SceneNode {
    scene
        .active_page()
        .and_then(|page| page.find(id))
        .cloned()
        .expect("node")
}

#[test]
fn opacity_and_fill_follow_the_keyframes_at_start_middle_and_end() {
    let doc = document(serde_json::json!({}));
    let start = node(&sample(&doc, MotionPreference::Full, 0), "hero");
    let middle = node(&sample(&doc, MotionPreference::Full, 50), "hero");
    let end = node(&sample(&doc, MotionPreference::Full, 100), "hero");
    assert!(
        start.effective_opacity().abs() < 0.001,
        "start {}",
        start.effective_opacity()
    );
    assert!(
        (middle.effective_opacity() - 0.5).abs() < 0.001,
        "mid {}",
        middle.effective_opacity()
    );
    assert!(
        (end.effective_opacity() - 1.0).abs() < 0.001,
        "end {}",
        end.effective_opacity()
    );
    let (s, m, e) = (start.fill.unwrap(), middle.fill.unwrap(), end.fill.unwrap());
    assert!(
        s.r < 0.01 && e.r > 0.99 && m.r > 0.4 && m.r < 0.6,
        "{s:?} {m:?} {e:?}"
    );
}

#[test]
fn a_time_far_past_the_end_holds_the_final_frame() {
    let doc = document(serde_json::json!({}));
    let late = node(&sample(&doc, MotionPreference::Full, 60_000), "hero");
    assert!(
        (late.effective_opacity() - 1.0).abs() < 0.001,
        "{}",
        late.effective_opacity()
    );
}

#[test]
fn a_node_without_motion_is_untouched() {
    let doc = document(serde_json::json!({}));
    for at_ms in [0, 50, 100] {
        let plain = node(&sample(&doc, MotionPreference::Full, at_ms), "plain");
        assert!((plain.effective_opacity() - 0.4).abs() < 0.001);
    }
}

#[test]
fn delay_holds_the_first_keyframe() {
    let mut doc = document(serde_json::json!({}));
    let source = serde_json::to_value(&doc).unwrap();
    let mut value = source;
    value["children"][0]["children"][0]["animations"][0]["delayMs"] = serde_json::json!(200);
    doc = jian_ops_schema::load_str(&value.to_string()).unwrap().value;
    let held = node(&sample(&doc, MotionPreference::Full, 150), "hero");
    assert!(
        held.effective_opacity().abs() < 0.001,
        "inside the delay {}",
        held.effective_opacity()
    );
    let moving = node(&sample(&doc, MotionPreference::Full, 250), "hero");
    assert!(
        (moving.effective_opacity() - 0.5).abs() < 0.01,
        "{}",
        moving.effective_opacity()
    );
}

#[test]
fn reduced_motion_from_the_host_gives_the_stable_state_at_every_time() {
    let doc = document(serde_json::json!({}));
    let at_start = node(&sample(&doc, MotionPreference::Reduced, 0), "hero");
    let at_middle = node(&sample(&doc, MotionPreference::Reduced, 50), "hero");
    assert_eq!(at_start.effective_opacity(), at_middle.effective_opacity());
}

#[test]
fn sampling_is_repeatable() {
    let doc = document(serde_json::json!({}));
    let first = node(&sample(&doc, MotionPreference::Full, 37), "hero");
    let second = node(&sample(&doc, MotionPreference::Full, 37), "hero");
    assert_eq!(first.effective_opacity(), second.effective_opacity());
    assert_eq!(first.fill, second.fill);
}

fn demo_document() -> jian_ops_schema::PenDocument {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../designs/animation-demo.op");
    let text = std::fs::read_to_string(&path).expect("designs/animation-demo.op");
    jian_ops_schema::load_str(&text).expect("demo loads").value
}

#[test]
fn the_shipped_animation_demo_loads_and_plays_every_kind_of_motion() {
    let doc = demo_document();
    let at = |ms| sample(&doc, MotionPreference::Full, ms);

    // Fade-up title: invisible at 0, fully visible well after 100 + 700 ms.
    assert!(node(&at(0), "title").effective_opacity() < 0.01);
    assert!((node(&at(1500), "title").effective_opacity() - 1.0).abs() < 0.001);
    // Staggered cards: the last card has not started when the first is mid-way.
    assert!(node(&at(0), "card-3").effective_opacity() < 0.01);
    let first_mid = node(&at(600), "card-1").effective_opacity();
    assert!(
        first_mid > 0.05 && first_mid < 1.0,
        "first card mid {first_mid}"
    );
    assert!(node(&at(600), "card-3").effective_opacity() < 0.05);
    assert!((node(&at(2000), "card-3").effective_opacity() - 1.0).abs() < 0.001);
    // Spinner rotates, then settles back at a full turn.
    assert!(node(&at(1500), "spinner").rotation.abs() > 0.1);
    // The live dot's colour moves during its first cycle.
    let start = node(&at(950), "live-dot").fill.unwrap();
    let mid = node(&at(1300), "live-dot").fill.unwrap();
    assert!(mid.r > start.r + 0.2, "{start:?} -> {mid:?}");
}
