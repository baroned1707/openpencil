//! Scene-side application of one bound / animated value to a
//! [`SceneNode`] — the `BindingTarget` → scene-field table shared by the
//! binding overlay pass and the animation override pass. Split out of
//! `binding_overlay.rs` to keep it under the 800-line cap.

use crate::scene_helpers::display_string;
use jian_core::binding::BindingTarget;
use jian_core::value::RuntimeValue;
use op_editor_ui::layout_scene::{
    Effect, SceneFillLayer, SceneGradient, SceneNode, SceneStroke, SceneStrokeAlign,
};
use op_editor_ui::Color;

/// Below this direct-paint opacity the baked alpha of a node's own colours
/// cannot be scaled back up (it was multiplied down to nothing), so they are
/// left as built. Only a leaf authored at ~0 gets here; see [`set_opacity`].
const MIN_RESCALE_OPACITY: f32 = 1.0e-4;

pub(crate) fn apply_value(node: &mut SceneNode, target: BindingTarget, value: &RuntimeValue) {
    match target {
        BindingTarget::Content => {
            node.text = Some(display_string(value));
            node.text_runs.clear();
        }
        BindingTarget::Value => apply_widget_value(node, value),
        BindingTarget::Checked => {
            if let (Some(widget), Some(checked)) = (node.widget.as_mut(), value.as_bool()) {
                widget.checked = Some(checked);
            }
        }
        BindingTarget::SelectedValue => {
            if let (Some(widget), Some(selected)) = (node.widget.as_mut(), value.as_str()) {
                widget.value_str = Some(selected.to_owned());
            }
        }
        BindingTarget::Visible => {
            if let Some(visible) = value.as_bool() {
                node.hidden = !visible;
            }
        }
        BindingTarget::Opacity => {
            if let Some(opacity) = number(value) {
                set_opacity(node, opacity.clamp(0.0, 1.0));
            }
        }
        BindingTarget::Fill | BindingTarget::TextColor => {
            if let Some(color) = color(value) {
                // The legacy `fill` carries the node's direct paint opacity
                // baked into its alpha (the fill layers do not: the painter
                // multiplies those by `node.opacity`).
                node.fill = Some(scale_alpha(color, node.opacity));
                if let Some(SceneFillLayer::Solid {
                    color: layer_color, ..
                }) = node.fill_layers.first_mut()
                {
                    *layer_color = color;
                }
            }
        }
        BindingTarget::Stroke => {
            if let Some(color) = color(value) {
                let color = scale_alpha(color, node.opacity);
                if let Some(stroke) = node.stroke.as_mut() {
                    stroke.color = color;
                } else {
                    node.stroke = Some(SceneStroke {
                        color,
                        width: 1.0,
                        sides: None,
                        align: SceneStrokeAlign::Center,
                    });
                }
            }
        }
        BindingTarget::CornerRadius => {
            if let Some(radius) = number(value) {
                node.corner_radius = radius.max(0.0);
                node.corner_radii = None;
            }
        }
        BindingTarget::X => {
            if let Some(x) = number(value) {
                node.bounds.origin.x = x;
            }
        }
        BindingTarget::Y => {
            if let Some(y) = number(value) {
                node.bounds.origin.y = y;
            }
        }
        // Paint-only visual offsets (the preview's `transform: translate`):
        // the whole subtree shifts on screen while the solved layout and
        // the hit-test tree stay where they are, which is what lets
        // `$scroll`-driven parallax and rise-in entrances pass the
        // PaintOnly gate.
        BindingTarget::TranslateX => {
            if let Some(dx) = number(value) {
                translate_subtree(node, dx, 0.0);
            }
        }
        BindingTarget::TranslateY => {
            if let Some(dy) = number(value) {
                translate_subtree(node, 0.0, dy);
            }
        }
        BindingTarget::Width => {
            if let Some(width) = number(value) {
                node.bounds.size.x = width.max(0.0);
            }
        }
        BindingTarget::Height => {
            if let Some(height) = number(value) {
                node.bounds.size.y = height.max(0.0);
            }
        }
        BindingTarget::Rotation => {
            if let Some(degrees) = number(value) {
                node.rotation = degrees.to_radians();
            }
        }
        BindingTarget::ScaleX => {
            if let Some(scale) = number(value) {
                scale_axis(node, scale, true);
            }
        }
        BindingTarget::ScaleY => {
            if let Some(scale) = number(value) {
                scale_axis(node, scale, false);
            }
        }
        BindingTarget::Variant | BindingTarget::ActiveState => {
            apply_structural_state(node, value);
        }
    }
}

/// Set a node's opacity so the node, its text and its whole subtree render at
/// `target` exactly once.
///
/// The scene builder bakes the authored opacity into a node's own direct paint
/// (`fill`, `stroke`, text runs, gradient / shader alpha, shadows) and mirrors
/// it in `node.opacity`; the fill layers, images and widgets read
/// `node.opacity` at paint time instead. Children are never baked: a node with
/// children keeps its authored opacity in `composite_opacity` and starts at
/// `node.opacity == 1`.
///
/// So the write rescales the baked colours by `target / node.opacity`, folds
/// the same ratio into every direct child's isolated layer (grandchildren sit
/// inside it), and drops the node's own layer opacity: opacity values are
/// absolute and replace the authored one. Because only a ratio is applied,
/// two writers on the same node (a binding, then a motion track) end at the
/// last value, not at their product.
///
/// Limits:
/// - A leaf authored at ~0 has no recoverable baked alpha, so its text and
///   legacy colours stay invisible while `node.opacity` (fill layers, images)
///   still follows the value.
/// - Once a write has taken a node to ~0, a later write to the same node cannot
///   bring its baked colours or its children back (the ratio is undefined and
///   is skipped).
/// - A node's own write replaces the layer opacity its parent folded in. Motion
///   writes are ordered children first to compose; a bound parent with an
///   animated child, or a bound child under a bound parent, does not compose.
fn set_opacity(node: &mut SceneNode, target: f32) {
    let current = node.opacity;
    if current > MIN_RESCALE_OPACITY {
        let ratio = target / current;
        rescale_direct_paint(node, ratio);
        for child in &mut node.children {
            child.composite_opacity = (child.composite_opacity * ratio).clamp(0.0, 1.0);
        }
    }
    node.composite_opacity = 1.0;
    node.opacity = target;
}

fn scale_alpha(color: Color, factor: f32) -> Color {
    Color {
        a: (color.a * factor).clamp(0.0, 1.0),
        ..color
    }
}

/// Multiply the alpha baked into a node's own paint by `ratio`.
fn rescale_direct_paint(node: &mut SceneNode, ratio: f32) {
    if (ratio - 1.0).abs() <= f32::EPSILON {
        return;
    }
    node.fill = node.fill.map(|fill| scale_alpha(fill, ratio));
    if let Some(stroke) = node.stroke.as_mut() {
        stroke.color = scale_alpha(stroke.color, ratio);
    }
    for run in &mut node.text_runs {
        run.fill = run.fill.map(|fill| scale_alpha(fill, ratio));
    }
    if let Some(
        SceneGradient::Linear { opacity, .. }
        | SceneGradient::Radial { opacity, .. }
        | SceneGradient::Mesh { opacity, .. },
    ) = node.gradient.as_mut()
    {
        *opacity = (*opacity * ratio).clamp(0.0, 1.0);
    }
    if let Some(shader) = node.shader.as_mut() {
        shader.opacity = (shader.opacity * ratio).clamp(0.0, 1.0);
    }
    for effect in &mut node.effects {
        if let Effect::DropShadow(shadow) = effect {
            shadow.color = scale_alpha(shadow.color, ratio);
        }
    }
}

fn apply_widget_value(node: &mut SceneNode, value: &RuntimeValue) {
    let Some(widget) = node.widget.as_mut() else {
        return;
    };
    match widget.kind.as_str() {
        "switch" | "checkbox" => widget.checked = value.as_bool(),
        "slider" | "progress" | "number_input" => widget.value_num = number(value),
        _ => widget.value_str = value.as_str().map(str::to_owned),
    }
}

fn apply_structural_state(node: &mut SceneNode, value: &RuntimeValue) {
    if let Some(widget) = node.widget.as_mut() {
        match widget.kind.as_str() {
            "switch" | "checkbox" => widget.checked = value.as_bool(),
            _ => widget.value_str = value.as_str().map(str::to_owned),
        }
        return;
    }
    let Some(active) = value.as_str() else {
        return;
    };
    for child in &mut node.children {
        child.hidden = child.id != active;
    }
}

fn number(value: &RuntimeValue) -> Option<f32> {
    value
        .as_f64()
        .map(|number| number as f32)
        .or_else(|| value.as_i64().map(|number| number as f32))
}

fn color(value: &RuntimeValue) -> Option<Color> {
    let color = jian_core::scene::Color::from_hex(value.as_str()?)?;
    Some(Color::rgba_u8(
        color.r(),
        color.g(),
        color.b(),
        f32::from(color.a()) / 255.0,
    ))
}

fn scale_axis(node: &mut SceneNode, scale: f32, horizontal: bool) {
    let scale = scale.max(0.0);
    if horizontal {
        let center = node.bounds.origin.x + node.bounds.size.x / 2.0;
        node.bounds.size.x *= scale;
        node.bounds.origin.x = center - node.bounds.size.x / 2.0;
    } else {
        let center = node.bounds.origin.y + node.bounds.size.y / 2.0;
        node.bounds.size.y *= scale;
        node.bounds.origin.y = center - node.bounds.size.y / 2.0;
    }
}

/// Shift a scene subtree by a visual offset: bounds, cached aggregate
/// bounds, polygon points and path anchors all move together so
/// strokes, fills and text stay attached to the node.
fn translate_subtree(node: &mut SceneNode, dx: f32, dy: f32) {
    if !dx.is_finite() || !dy.is_finite() || (dx == 0.0 && dy == 0.0) {
        return;
    }
    node.bounds.origin.x += dx;
    node.bounds.origin.y += dy;
    if node.aggregate_bounds_cache.size.x > 0.0 || node.aggregate_bounds_cache.size.y > 0.0 {
        node.aggregate_bounds_cache.origin.x += dx;
        node.aggregate_bounds_cache.origin.y += dy;
    }
    for point in &mut node.points {
        point.x += dx;
        point.y += dy;
    }
    for anchor in &mut node.path_anchors {
        anchor.pos.x += dx;
        anchor.pos.y += dy;
        if let Some(handle) = &mut anchor.handle_in {
            handle.x += dx;
            handle.y += dy;
        }
        if let Some(handle) = &mut anchor.handle_out {
            handle.x += dx;
            handle.y += dy;
        }
    }
    for child in &mut node.children {
        translate_subtree(child, dx, dy);
    }
}
