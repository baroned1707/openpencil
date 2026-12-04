use super::*;
use crate::design_form::DesignForm;
use crate::issue::{FixProperty, IssueSeverity};

fn root(children: serde_json::Value) -> PenNode {
    serde_json::from_value(serde_json::json!({
        "type":"frame","id":"root","width":390,"height":844,"children":children
    }))
    .expect("lint fixture")
}

#[test]
fn warns_for_more_than_32_animated_nodes() {
    let children = (0..33)
        .map(|i| serde_json::json!({"type":"rectangle","id":format!("n{i}"),"animations":[
            {"trigger":"mount","keyframes":[{"offset":0,"values":{"opacity":0}},{"offset":1,"values":{"opacity":1}}],"durationMs":200}
        ]}))
        .collect();
    let issues = detect_motion_budget(&root(children), DesignForm::MobileScreen);
    assert!(issues.iter().any(|issue| issue.reason.contains("32")));
    assert!(issues
        .iter()
        .all(|issue| issue.severity == IssueSeverity::Warning));
    assert!(issues
        .iter()
        .all(|issue| issue.property == FixProperty::None));
}

#[test]
fn warns_for_long_duration_and_non_whitelisted_property() {
    let node = serde_json::json!({
        "type":"rectangle","id":"hero",
        "animations":[{"trigger":"mount","keyframes":[
            {"offset":0,"values":{"opacity":0,"width":10}},
            {"offset":1,"values":{"opacity":1,"width":100}}
        ],"durationMs":1501}],
        "transition":{"properties":["x"]}
    });
    let issues = detect_motion_budget(
        &root(serde_json::Value::Array(vec![node])),
        DesignForm::Page,
    );
    assert!(issues.iter().any(|issue| issue.reason.contains("1500")));
    assert!(issues.iter().any(|issue| issue.reason.contains("`x`")));
}

#[test]
fn clean_motion_document_has_no_motion_budget_warning() {
    let node = serde_json::json!({
        "type":"rectangle","id":"hero",
        "animations":[{"trigger":"mount","keyframes":[
            {"offset":0,"values":{"opacity":0}},
            {"offset":1,"values":{"opacity":1}}
        ],"durationMs":400}],
        "transition":{"durationMs":200,"properties":["opacity","fill"]}
    });
    assert!(detect_motion_budget(
        &root(serde_json::Value::Array(vec![node])),
        DesignForm::Page
    )
    .is_empty());
}

#[test]
fn warns_when_a_bezier_x_control_point_leaves_the_unit_range() {
    let node = serde_json::json!({
        "type":"rectangle","id":"hero",
        "animations":[{"trigger":"mount","keyframes":[
            {"offset":0,"values":{"opacity":0}},
            {"offset":1,"values":{"opacity":1}}
        ],"durationMs":400,"easing":{"cubicBezier":[1.2,0.0,0.5,1.0]}}],
        "transition":{"durationMs":200,"easing":{"cubicBezier":[0.2,0.0,-0.1,1.0]}}
    });
    let issues = detect_motion_budget(
        &root(serde_json::Value::Array(vec![node])),
        DesignForm::Page,
    );
    let bezier: Vec<_> = issues
        .iter()
        .filter(|issue| issue.reason.contains("cubic-bezier"))
        .collect();
    assert_eq!(
        bezier.len(),
        2,
        "one for the animation, one for the transition: {issues:?}"
    );
    assert!(bezier
        .iter()
        .all(|issue| issue.severity == IssueSeverity::Warning));
}

#[test]
fn a_bezier_that_only_overshoots_in_y_is_allowed() {
    let node = serde_json::json!({
        "type":"rectangle","id":"hero",
        "animations":[{"trigger":"mount","keyframes":[
            {"offset":0,"values":{"translateX":0}},
            {"offset":1,"values":{"translateX":100}}
        ],"durationMs":400,"easing":{"cubicBezier":[0.34,1.56,0.64,1.0]}}]
    });
    assert!(detect_motion_budget(
        &root(serde_json::Value::Array(vec![node])),
        DesignForm::Page
    )
    .is_empty());
}

fn faded(id: &str, delay_ms: u64) -> serde_json::Value {
    serde_json::json!({"type":"rectangle","id":id,"animations":[
        {"trigger":"inView","keyframes":[{"offset":0,"values":{"opacity":0}},{"offset":1,"values":{"opacity":1}}],
         "durationMs":200,"delayMs":delay_ms}
    ]})
}

fn scaled(id: &str, delay_ms: u64) -> serde_json::Value {
    serde_json::json!({"type":"rectangle","id":id,"animations":[
        {"trigger":"inView","keyframes":[{"offset":0,"values":{"scaleX":0.9}},{"offset":1,"values":{"scaleX":1}}],
         "durationMs":200,"delayMs":delay_ms}
    ]})
}

fn stagger_issues(children: Vec<serde_json::Value>) -> Vec<crate::issue::Issue> {
    detect_motion_budget(&root(serde_json::Value::Array(children)), DesignForm::Page)
        .into_iter()
        .filter(|issue| issue.reason.contains("staggers"))
        .collect()
}

fn stepped(count: u64, step_ms: u64) -> Vec<serde_json::Value> {
    (0..count)
        .map(|index| faded(&format!("item{index}"), index * step_ms))
        .collect()
}

#[test]
fn stagger_under_the_limit_is_clean() {
    assert!(
        stagger_issues(stepped(8, 70)).is_empty(),
        "last start 490 ms"
    );
}

#[test]
fn stagger_whose_last_delay_is_exactly_the_limit_is_clean() {
    // 11 siblings x 60 ms is the cap the interactivity skill recommends.
    assert!(
        stagger_issues(stepped(11, 60)).is_empty(),
        "last start 600 ms"
    );
}

#[test]
fn stagger_just_above_the_limit_warns_with_parent_count_and_last_delay() {
    let issues = stagger_issues(stepped(12, 55));
    assert_eq!(issues.len(), 1, "{issues:?}");
    let issue = &issues[0];
    assert_eq!(issue.node_id, "item11");
    assert_eq!(issue.severity, IssueSeverity::Warning);
    assert_eq!(issue.property, FixProperty::None);
    assert_eq!(issue.current_value, serde_json::json!(605));
    assert!(issue.reason.contains("`root`"), "{}", issue.reason);
    assert!(issue.reason.contains("12 sibling"), "{}", issue.reason);
    assert!(
        issue.reason.contains("starts at 605 ms"),
        "{}",
        issue.reason
    );
    assert!(issue.reason.contains("above 600 ms"), "{}", issue.reason);
    assert!(
        issue.reason.contains("animate only the first"),
        "{}",
        issue.reason
    );
}

#[test]
fn stagger_over_the_limit_reports_the_largest_delay() {
    let issues = stagger_issues(stepped(12, 80));
    assert_eq!(issues.len(), 1, "{issues:?}");
    assert!(issues[0].reason.contains("12 sibling"));
    assert!(issues[0].reason.contains("starts at 880 ms"));
    assert_eq!(issues[0].current_value, serde_json::json!(880));
}

#[test]
fn one_big_delay_is_not_a_stagger() {
    assert!(stagger_issues(vec![faded("hero", 900)]).is_empty());
    assert!(
        stagger_issues(vec![faded("a", 900), faded("b", 900), faded("c", 900)]).is_empty(),
        "equal delays are one beat, not an accumulating step"
    );
    assert!(
        stagger_issues(vec![faded("a", 0), faded("b", 900)]).is_empty(),
        "fewer than three siblings"
    );
}

#[test]
fn mixed_presets_do_not_form_a_group() {
    let children = vec![
        faded("a", 0),
        scaled("b", 300),
        faded("c", 600),
        scaled("d", 900),
    ];
    assert!(stagger_issues(children).is_empty());
}

#[test]
fn nested_groups_are_counted_separately() {
    let inner = |id: &str, step_ms: u64| {
        serde_json::json!({"type":"frame","id":id,"children":stepped(4, step_ms)
            .into_iter()
            .enumerate()
            .map(|(index, mut child)| {
                child["id"] = serde_json::json!(format!("{id}-{index}"));
                child
            })
            .collect::<Vec<_>>()})
    };
    // Outer wrappers carry no animation; each inner list is judged on its own.
    let issues = stagger_issues(vec![inner("slow", 250), inner("fast", 50)]);
    assert_eq!(issues.len(), 1, "{issues:?}");
    assert!(issues[0].reason.contains("`slow`"));
    assert_eq!(issues[0].node_id, "slow-3");
}

fn faded_once(id: &str, delay_ms: u64, once: bool) -> serde_json::Value {
    let mut node = faded(id, delay_ms);
    node["animations"][0]["once"] = serde_json::json!(once);
    node
}

fn faded_siblings(delays: &[u64]) -> Vec<serde_json::Value> {
    delays
        .iter()
        .enumerate()
        .map(|(index, delay)| faded(&format!("item{index}"), *delay))
        .collect()
}

#[test]
fn two_items_together_then_one_late_item_is_not_a_stagger() {
    assert!(stagger_issues(faded_siblings(&[0, 0, 900])).is_empty());
}

#[test]
fn steady_steps_to_900_ms_warn() {
    let issues = stagger_issues(faded_siblings(&[0, 300, 600, 900]));
    assert_eq!(issues.len(), 1, "{issues:?}");
    assert_eq!(issues[0].node_id, "item3");
}

#[test]
fn equal_delays_at_the_start_then_rising_steps_warn() {
    let issues = stagger_issues(faded_siblings(&[0, 0, 400, 800]));
    assert_eq!(issues.len(), 1, "{issues:?}");
    assert_eq!(issues[0].current_value, serde_json::json!(800));
}

#[test]
fn descending_delays_are_not_a_stagger() {
    assert!(stagger_issues(faded_siblings(&[900, 600, 300, 0])).is_empty());
}

#[test]
fn a_child_without_animation_between_staggered_siblings_is_skipped() {
    let children = vec![
        faded("a", 0),
        serde_json::json!({"type":"rectangle","id":"plain"}),
        faded("b", 400),
        faded("c", 800),
    ];
    let issues = stagger_issues(children);
    assert_eq!(issues.len(), 1, "{issues:?}");
    assert!(
        issues[0].reason.contains("3 sibling"),
        "{}",
        issues[0].reason
    );
    assert_eq!(issues[0].node_id, "c");
}

#[test]
fn a_child_carrying_the_same_preset_twice_counts_once_at_its_latest_start() {
    let mut late = faded("b", 100);
    let second = late["animations"][0].clone();
    let mut second = second;
    second["delayMs"] = serde_json::json!(700);
    late["animations"]
        .as_array_mut()
        .expect("animations array")
        .push(second);
    let issues = stagger_issues(vec![faded("a", 0), late, faded("c", 800), faded("d", 900)]);
    assert_eq!(issues.len(), 1, "{issues:?}");
    assert!(
        issues[0].reason.contains("4 sibling"),
        "{}",
        issues[0].reason
    );
    assert_eq!(issues[0].node_id, "d");
}

#[test]
fn repeating_and_once_only_animations_do_not_share_a_group() {
    let children = vec![
        faded_once("a", 0, true),
        faded_once("b", 300, false),
        faded_once("c", 600, true),
        faded_once("d", 900, false),
    ];
    assert!(stagger_issues(children).is_empty());
}
