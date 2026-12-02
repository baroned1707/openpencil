//! Preview against browser-measured motion vectors.
//!
//! `tests/fixtures/motion-vectors.json` is written by `tools/motion_vectors.py`
//! from headless Chromium: for each sample document it holds the computed
//! opacity, transform parts, fill and corner radius at several times. Each case
//! is sampled here with `sample_motion_scene` and compared within tolerances.
//!
//! `KNOWN_FAILURES` lists cases Preview does not match yet. A listed case must
//! fail (so the list cannot go stale) and every other case must pass.

use std::collections::BTreeMap;

use jian_ops_schema::motion::MotionPreference;
use op_editor_ui::layout_scene::SceneNode;
use serde_json::Value;

use crate::motion_sample::sample_motion_scene;
use crate::session::test_measure;

const KNOWN_FAILURES: &[&str] = &[
    // The exporter folds translate, scale and rotate into one `transform` and
    // lets a keyframe overwrite the authored rotation; Preview composes them
    // independently.
    "compose-rotation-and-nonuniform-scale",
    "compose-translate-rotate-scale",
    "authored-rotation-survives-a-translate-animation",
];

const TOLERANCE_PX: f64 = 0.5;
const TOLERANCE_OPACITY: f64 = 0.005;
const TOLERANCE_DEGREES: f64 = 0.05;
const TOLERANCE_SCALE: f64 = 0.005;
const TOLERANCE_CHANNEL: f64 = 1.0;

fn tolerance(property: &str) -> f64 {
    match property {
        "opacity" => TOLERANCE_OPACITY,
        "translateX" | "translateY" | "cornerRadius" => TOLERANCE_PX,
        "rotation" => TOLERANCE_DEGREES,
        "scaleX" | "scaleY" => TOLERANCE_SCALE,
        "fill" => TOLERANCE_CHANNEL,
        other => panic!("no tolerance for {other}"),
    }
}

/// The subject's authored geometry, read from the case document itself.
struct Authored {
    center: (f64, f64),
    size: (f64, f64),
}

fn authored_geometry(document: &Value) -> Authored {
    let subject = &document["children"][0]["children"][0];
    let number = |key: &str| subject[key].as_f64().expect("subject geometry");
    Authored {
        center: (
            number("x") + number("width") / 2.0,
            number("y") + number("height") / 2.0,
        ),
        size: (number("width"), number("height")),
    }
}

/// What Preview shows for one property, in the units the browser reports:
/// translate is the shift of the node's centre, scale the size ratio.
fn preview_value(property: &str, node: &SceneNode, authored: &Authored) -> Vec<f64> {
    let center_x = f64::from(node.bounds.origin.x) + f64::from(node.bounds.size.x) / 2.0;
    let center_y = f64::from(node.bounds.origin.y) + f64::from(node.bounds.size.y) / 2.0;
    match property {
        "opacity" => vec![f64::from(node.opacity * node.composite_opacity)],
        "translateX" => vec![center_x - authored.center.0],
        "translateY" => vec![center_y - authored.center.1],
        "scaleX" => vec![f64::from(node.bounds.size.x) / authored.size.0],
        "scaleY" => vec![f64::from(node.bounds.size.y) / authored.size.1],
        "rotation" => vec![f64::from(node.rotation.to_degrees())],
        "cornerRadius" => vec![f64::from(node.corner_radius)],
        "fill" => {
            let color = node.fill.expect("subject has a fill");
            [color.r, color.g, color.b, color.a]
                .iter()
                .map(|channel| f64::from(*channel) * 255.0)
                .collect()
        }
        other => panic!("unknown property {other}"),
    }
}

fn numbers(value: &Value) -> Vec<f64> {
    match value {
        Value::Array(items) => items
            .iter()
            .map(|item| item.as_f64().expect("number"))
            .collect(),
        other => vec![other.as_f64().expect("number")],
    }
}

fn run_case(case: &Value) -> Result<(), String> {
    let document = jian_ops_schema::load_str(&case["document"].to_string())
        .expect("case document loads")
        .value;
    let authored = authored_geometry(&case["document"]);
    let compare: Vec<&str> = case["compare"]
        .as_array()
        .expect("compare list")
        .iter()
        .map(|name| name.as_str().expect("property name"))
        .collect();
    let mut mismatches = Vec::new();
    for (time, expected) in case["expected"].as_object().expect("expected values") {
        let at_ms: u64 = time.parse().expect("time in ms");
        let scene = sample_motion_scene(
            &document,
            (400.0, 400.0),
            &BTreeMap::new(),
            0,
            false,
            test_measure(),
            MotionPreference::Full,
            at_ms,
        )
        .expect("sampled scene");
        let node = scene
            .active_page()
            .and_then(|page| page.find("subject"))
            .cloned()
            .expect("subject node");
        for property in &compare {
            let actual = preview_value(property, &node, &authored);
            let wanted = numbers(&expected[*property]);
            assert_eq!(
                actual.len(),
                wanted.len(),
                "{} {property} at t={at_ms}ms: preview gives {} values, fixture has {}",
                case["name"],
                actual.len(),
                wanted.len()
            );
            for (index, (got, want)) in actual.iter().zip(&wanted).enumerate() {
                // A fully transparent colour has no visible hue: the browser
                // reports premultiplied zeros there while Preview may keep the
                // authored channels. Alpha (index 3) is always compared.
                let invisible_hue = *property == "fill" && index < 3 && wanted[3] < 0.5;
                if invisible_hue {
                    continue;
                }
                if (got - want).abs() > tolerance(property) {
                    mismatches.push(format!(
                        "t={at_ms}ms {property}[{index}]: preview {got:.3}, browser {want:.3}"
                    ));
                }
            }
        }
    }
    if mismatches.is_empty() {
        Ok(())
    } else {
        Err(mismatches.join("\n"))
    }
}

fn fixture() -> Value {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/motion-vectors.json");
    let text = std::fs::read_to_string(path).expect("motion-vectors.json");
    serde_json::from_str(&text).expect("motion vectors parse")
}

#[test]
fn preview_matches_the_browser_measured_vectors() {
    let vectors = fixture();
    let cases = vectors["cases"].as_array().expect("cases");
    let names: Vec<&str> = cases
        .iter()
        .map(|case| case["name"].as_str().expect("case name"))
        .collect();
    let mut problems = Vec::new();
    for known in KNOWN_FAILURES {
        if !names.contains(known) {
            problems.push(format!(
                "{known}: listed in KNOWN_FAILURES but not in the fixture"
            ));
        }
    }
    for case in cases {
        let name = case["name"].as_str().expect("case name");
        let known = KNOWN_FAILURES.contains(&name);
        match (run_case(case), known) {
            (Ok(()), false) | (Err(_), true) => {}
            (Err(diff), false) => problems.push(format!("{name}:\n{diff}")),
            (Ok(()), true) => problems.push(format!(
                "{name}: listed in KNOWN_FAILURES but now matches the browser; remove it"
            )),
        }
    }
    assert!(problems.is_empty(), "\n{}", problems.join("\n\n"));
}
