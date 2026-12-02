use super::*;
use serde_json::{json, Value};

/// One animation declaration with the given trigger, timing and iterations.
fn animation(trigger: &str, delay_ms: u64, duration_ms: u64, iterations: u32) -> Value {
    json!({
        "trigger": trigger,
        "durationMs": duration_ms,
        "delayMs": delay_ms,
        "iterations": iterations,
        "keyframes": [
            {"offset": 0, "values": {"opacity": 0}},
            {"offset": 1, "values": {"opacity": 1}}
        ]
    })
}

/// A frame node with the given id, animations and children.
fn frame(id: &str, animations: Vec<Value>, children: Vec<Value>) -> Value {
    json!({
        "type": "frame", "id": id, "width": 100, "height": 100,
        "animations": animations,
        "children": children
    })
}

fn node(value: Value) -> PenNode {
    serde_json::from_value(value).expect("test node parses")
}

/// `(node_id, animation_index, start_ms, iteration_ms, end_ms)` of each strip.
fn summary(projection: &TimelineProjection) -> Vec<(&str, usize, u64, u64, u64)> {
    projection
        .strips
        .iter()
        .map(|strip| {
            (
                strip.node_id.as_str(),
                strip.animation_index,
                strip.start_ms,
                strip.iteration_ms,
                strip.end_ms,
            )
        })
        .collect()
}

#[test]
fn single_animation_runs_from_zero_for_one_duration() {
    let projection = project(&node(frame(
        "root",
        vec![animation("mount", 0, 400, 1)],
        vec![],
    )));
    assert_eq!(summary(&projection), vec![("root", 0, 0, 400, 400)]);
    assert_eq!(projection.ruler_ms, 400);
}

#[test]
fn nested_animations_come_in_document_order_and_ruler_is_the_latest_end() {
    let tree = frame(
        "root",
        vec![animation("mount", 0, 300, 1)],
        vec![
            frame(
                "first",
                vec![animation("mount", 0, 900, 1)],
                vec![frame("deep", vec![animation("mount", 100, 200, 1)], vec![])],
            ),
            frame("second", vec![animation("mount", 0, 500, 1)], vec![]),
        ],
    );
    let projection = project(&node(tree));
    assert_eq!(
        summary(&projection),
        vec![
            ("root", 0, 0, 300, 300),
            ("first", 0, 0, 900, 900),
            ("deep", 0, 100, 200, 300),
            ("second", 0, 0, 500, 500),
        ]
    );
    assert_eq!(projection.ruler_ms, 900);
}

#[test]
fn delay_moves_the_start_and_the_end() {
    let projection = project(&node(frame(
        "root",
        vec![animation("mount", 250, 400, 1)],
        vec![],
    )));
    assert_eq!(summary(&projection), vec![("root", 0, 250, 400, 650)]);
    assert_eq!(projection.ruler_ms, 650);
}

#[test]
fn several_iterations_multiply_the_duration() {
    let projection = project(&node(frame(
        "root",
        vec![animation("mount", 100, 200, 3)],
        vec![],
    )));
    assert_eq!(summary(&projection), vec![("root", 0, 100, 200, 700)]);
    assert_eq!(projection.ruler_ms, 700);
}

#[test]
fn zero_iterations_yield_an_empty_strip_at_the_delay() {
    let projection = project(&node(frame(
        "root",
        vec![animation("mount", 120, 400, 0)],
        vec![],
    )));
    assert_eq!(summary(&projection), vec![("root", 0, 120, 400, 120)]);
    assert_eq!(projection.ruler_ms, 120);
}

#[test]
fn no_animations_give_no_strips_and_a_zero_ruler() {
    let projection = project(&node(frame(
        "root",
        vec![],
        vec![frame("child", vec![], vec![])],
    )));
    assert!(projection.strips.is_empty());
    assert_eq!(projection.ruler_ms, 0);
}

#[test]
fn both_triggers_are_projected_with_the_trigger_recorded() {
    let tree = frame(
        "root",
        vec![
            animation("mount", 0, 300, 1),
            animation("inView", 50, 200, 1),
        ],
        vec![],
    );
    let projection = project(&node(tree));
    let triggers: Vec<MotionTrigger> = projection.strips.iter().map(|s| s.trigger).collect();
    assert_eq!(triggers, vec![MotionTrigger::Mount, MotionTrigger::InView]);
    assert_eq!(
        summary(&projection),
        vec![("root", 0, 0, 300, 300), ("root", 1, 50, 200, 250)]
    );
}

#[test]
fn huge_values_saturate_instead_of_wrapping() {
    let projection = project(&node(frame(
        "root",
        vec![animation("mount", u64::MAX - 1, u64::MAX, u32::MAX)],
        vec![],
    )));
    assert_eq!(projection.ruler_ms, u64::MAX);
}
