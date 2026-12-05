//! Tests for the spinning-loader rotation helper in `icons.rs`.

use super::loader_rotation_radians;

#[test]
fn loader_rotation_wraps_once_per_second() {
    assert_eq!(loader_rotation_radians(0), 0.0);
    assert!((loader_rotation_radians(250) - std::f32::consts::FRAC_PI_2).abs() < 0.0001);
    assert_eq!(loader_rotation_radians(1_000), 0.0);
}
