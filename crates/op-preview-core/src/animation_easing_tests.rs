use super::*;

const NON_OVERSHOOTING: [Easing; 9] = [
    Easing::Linear,
    Easing::Ease,
    Easing::EaseIn,
    Easing::EaseOut,
    Easing::EaseInOut,
    Easing::Standard,
    Easing::Emphasized,
    Easing::EmphasizedDecelerate,
    Easing::EmphasizedAccelerate,
];

#[test]
fn every_easing_starts_at_zero_and_ends_at_one_exactly() {
    let overshooting = Easing::CubicBezier(0.34, 1.56, 0.64, 1.0);
    let mut failures = Vec::new();
    for easing in NON_OVERSHOOTING.into_iter().chain([overshooting]) {
        let start = ease(easing, 0.0);
        let end = ease(easing, 1.0);
        if start != 0.0 || end != 1.0 {
            failures.push(format!("{easing:?}: ease(0)={start:?} ease(1)={end:?}"));
        }
    }
    assert!(
        failures.is_empty(),
        "inexact ends:\n{}",
        failures.join("\n")
    );
}

#[test]
fn non_overshooting_easings_never_decrease() {
    for easing in NON_OVERSHOOTING {
        let mut previous = ease(easing, 0.0);
        for step in 1..=20 {
            let progress = step as f32 * 0.05;
            let value = ease(easing, progress);
            assert!(
                value >= previous,
                "{easing:?} decreased at {progress}: {previous} -> {value}"
            );
            previous = value;
        }
    }
}
