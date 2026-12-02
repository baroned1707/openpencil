//! Keyframe stops of one property, completed the way CSS completes them: a
//! property absent from the first or the last keyframe animates from, or to,
//! the node's own (underlying) value.

use jian_core::action::services::AnimationProperty;
use op_editor_ui::layout_scene::LayoutScene;
use op_editor_ui::Color;
use serde_json::Value;

use crate::animation::scene_color;

/// Below this node opacity the baked alpha cannot be divided back out.
const MIN_RECOVERABLE_OPACITY: f32 = 1e-4;

/// The value `property` of `target` has when no animation applies, in the form
/// the animation pipeline writes back (`apply_value`'s input). `base` is the
/// sampled scene value, returned unchanged for every property whose sampled
/// value already is that input.
///
/// The scene bakes a node's opacity into the alpha of its fill and stroke
/// colours, and `apply_value` bakes it again when it writes a colour, so a
/// colour completed from the baked scene value would be dimmed twice. The
/// opacity is divided back out here instead.
pub(crate) fn underlying_value(
    scene: &LayoutScene,
    target: &str,
    property: &AnimationProperty,
    base: &Value,
) -> Value {
    let Some(node) = scene.active_page().and_then(|page| page.find(target)) else {
        return base.clone();
    };
    let baked = match property {
        AnimationProperty::Fill => node.fill,
        AnimationProperty::Stroke => node.stroke.map(|stroke| stroke.color),
        _ => return base.clone(),
    };
    match baked {
        Some(color) if node.opacity >= MIN_RECOVERABLE_OPACITY => {
            Value::String(scene_color(Color {
                a: (color.a / node.opacity).clamp(0.0, 1.0),
                ..color
            }))
        }
        _ => base.clone(),
    }
}

/// `stops` are `(offset, value)` pairs of one property in ascending offset
/// order. `underlying` is the value the property has when no animation applies.
pub(crate) fn with_underlying_ends(
    mut stops: Vec<(f32, Value)>,
    underlying: &Value,
) -> Vec<(f32, Value)> {
    if stops.first().is_some_and(|(offset, _)| *offset > 0.0) {
        stops.insert(0, (0.0, underlying.clone()));
    }
    if stops.last().is_some_and(|(offset, _)| *offset < 1.0) {
        stops.push((1.0, underlying.clone()));
    }
    stops
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn complete_stops_are_unchanged() {
        let stops = vec![(0.0, json!(1)), (1.0, json!(2))];
        assert_eq!(with_underlying_ends(stops.clone(), &json!(9)), stops);
    }

    #[test]
    fn a_missing_first_stop_starts_at_the_underlying_value() {
        let stops = vec![(0.5, json!(100)), (1.0, json!(100))];
        assert_eq!(
            with_underlying_ends(stops, &json!(0)),
            vec![(0.0, json!(0)), (0.5, json!(100)), (1.0, json!(100))]
        );
    }

    #[test]
    fn a_missing_last_stop_ends_at_the_underlying_value() {
        let stops = vec![(0.0, json!(50)), (0.5, json!(100))];
        assert_eq!(
            with_underlying_ends(stops, &json!(0)),
            vec![(0.0, json!(50)), (0.5, json!(100)), (1.0, json!(0))]
        );
    }

    #[test]
    fn no_stops_stay_empty() {
        assert!(with_underlying_ends(Vec::new(), &json!(0)).is_empty());
    }
}
