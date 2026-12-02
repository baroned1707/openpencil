//! Keyframe stops of one property, completed the way CSS completes them: a
//! property absent from the first or the last keyframe animates from, or to,
//! the node's own (underlying) value.

use serde_json::Value;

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
