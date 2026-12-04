//! Minimal HTML/CSS export for document-level motion declarations.

use super::{node_children, node_hidden, root_nodes};
use crate::{fmt_num, html_escape};
use jian_ops_schema::motion::{
    Easing, MotionTrigger, NodeAnimation, NodeAnimationFillMode, Transition,
};
use jian_ops_schema::node::PenNode;
use jian_ops_schema::PenDocument;
use op_editor_core::PenNodeExt;
use serde_json::Value;
use std::collections::BTreeMap;

/// Render all motion CSS for the HTML target. An empty string means the
/// document has no visible node with a transition or animation declaration.
pub(super) fn render(doc: &PenDocument) -> String {
    let mut animated = Vec::new();
    for node in root_nodes(doc) {
        collect_animated_nodes(node, &mut animated);
    }
    if animated.is_empty() {
        return String::new();
    }

    let mut out = String::new();
    for node in &animated {
        if let Some(animations) = node.motion_declarations().1 {
            for (index, animation) in animations.iter().enumerate() {
                render_keyframes(&mut out, node.id_str(), index, animation);
            }
        }
    }
    render_node_rules(&mut out, &animated);
    if animated.iter().any(|node| has_in_view_animation(node)) {
        render_focus_rule(&mut out);
    }
    if doc.motion == Some(jian_ops_schema::motion::MotionPreference::Reduced) {
        out.push_str("/* Authored motion preference: reduced */\n");
        render_reduced_block(&mut out, &animated, false);
    }
    render_reduced_block(&mut out, &animated, true);
    out
}

/// Class the exported script puts on `<html>` before first paint; the
/// paused `inView` rules apply only under it.
pub(super) const IN_VIEW_SCRIPT_CLASS: &str = "op-in-view-js";
/// Class the script adds to a node once it is visible.
pub(super) const IN_VIEW_CLASS: &str = "op-in-view";
/// Class the script adds, on keyboard focus, to an `inView` node and its
/// animated ancestors: the node shows at once, without its delay.
pub(super) const IN_VIEW_FOCUS_CLASS: &str = "op-in-view-focus";

/// Whether any visible animated node has an `inView` animation, i.e. whether
/// the export needs its IntersectionObserver script.
pub(super) fn has_in_view(doc: &PenDocument) -> bool {
    let mut animated = Vec::new();
    for node in root_nodes(doc) {
        collect_animated_nodes(node, &mut animated);
    }
    animated.iter().any(|node| has_in_view_animation(node))
}

fn collect_animated_nodes<'a>(node: &'a PenNode, out: &mut Vec<&'a PenNode>) {
    if node_hidden(node) {
        return;
    }
    let (transition, animations) = node.motion_declarations();
    if transition.is_some() || animations.is_some_and(|items| !items.is_empty()) {
        out.push(node);
    }
    for child in node_children(node) {
        collect_animated_nodes(child, out);
    }
}

fn render_keyframes(out: &mut String, node_id: &str, index: usize, animation: &NodeAnimation) {
    let name = animation_name(node_id, index);
    out.push_str(&format!("@keyframes {name} {{\n"));
    for keyframe in &animation.keyframes {
        out.push_str(&format!(
            "  {}% {{\n",
            fmt_num(f64::from(keyframe.offset) * 100.0)
        ));
        for (property, value) in keyframe_declarations(&keyframe.values) {
            out.push_str(&format!("    {property}: {value};\n"));
        }
        out.push_str("  }\n");
    }
    out.push_str("}\n");
}

fn render_reduced_block(out: &mut String, nodes: &[&PenNode], media: bool) {
    if media {
        out.push_str("@media (prefers-reduced-motion: reduce) {\n");
    }
    let indent = if media { "  " } else { "" };
    for node in nodes {
        out.push_str(&format!(
            "{indent}{} {{\n{indent}  animation: none;\n{indent}  transition: none;\n",
            selector(node.id_str())
        ));
        // `!important`: the element's inline `background`, `border`,
        // `border-radius` and `rotate` would otherwise beat these.
        for (property, value) in final_values(node) {
            out.push_str(&format!("{indent}  {property}: {value} !important;\n"));
        }
        out.push_str(&format!("{indent}}}\n"));
    }
    if media {
        out.push_str("}\n");
    }
}

/// What a reduced-motion reader sees instead of the animation: the last
/// keyframe (highest offset) of every `forwards` animation, later
/// animations overriding earlier ones. `fillMode: none` animations leave
/// the authored values alone.
fn final_values(node: &PenNode) -> Vec<(String, String)> {
    let Some(animations) = node.motion_declarations().1 else {
        return Vec::new();
    };
    let mut values: BTreeMap<String, String> = BTreeMap::new();
    for animation in animations
        .iter()
        .filter(|animation| animation.fill_mode == NodeAnimationFillMode::Forwards)
    {
        let Some(last) = animation
            .keyframes
            .iter()
            .max_by(|a, b| a.offset.total_cmp(&b.offset))
        else {
            continue;
        };
        for (property, value) in keyframe_declarations(&last.values) {
            values.insert(property, value);
        }
    }
    values.into_iter().collect()
}

/// Stylesheet rules per animated node. These come before the
/// reduced-motion rules, which override them by source order.
///
/// A node with `inView` animations gets two extra rules after its base
/// rule: a script-marked one that declares every animation with the `inView`
/// ones paused, and one that runs them once the script adds `op-in-view`.
/// Without the script (or with reduced motion) nothing is paused.
fn render_node_rules(out: &mut String, nodes: &[&PenNode]) {
    for node in nodes {
        let declarations = node_declarations(node);
        if !declarations.is_empty() {
            out.push_str(&format!("{} {{\n", selector(node.id_str())));
            for (property, value) in declarations {
                out.push_str(&format!("  {property}: {value};\n"));
            }
            out.push_str("}\n");
        }
        if has_in_view_animation(node) {
            render_in_view_rules(out, node);
        }
    }
}

fn animations_of(node: &PenNode) -> &[NodeAnimation] {
    node.motion_declarations().1.map_or(&[], Vec::as_slice)
}

fn has_in_view_animation(node: &PenNode) -> bool {
    animations_of(node)
        .iter()
        .any(|animation| animation.trigger == MotionTrigger::InView)
}

/// The rule behind `op-in-view-focus`. Its specificity (0,2,0) beats the
/// per-node rules (0,1,0), so the delay inside their `animation` shorthand is
/// overridden. It never touches `animation-name`, so the reduced-motion
/// blocks that follow still disable the animation with `animation: none`.
/// `animation-delay: 0s` applies to every animation of the node, so on a
/// mixed node it also drops the delay of a mount animation.
fn render_focus_rule(out: &mut String) {
    out.push_str(&format!(
        ":where(.{IN_VIEW_SCRIPT_CLASS}) [data-op-in-view].{IN_VIEW_FOCUS_CLASS} {{\n  animation-delay: 0s;\n  animation-play-state: running;\n}}\n"
    ));
}

/// One `animation` list entry. `index` is the position among ALL the node's
/// animations, so keyframe names stay stable whatever the trigger.
fn animation_css(node_id: &str, index: usize, animation: &NodeAnimation) -> String {
    format!(
        "{} {}ms {} {}ms {} {}",
        animation_name(node_id, index),
        animation.duration_ms,
        easing_to_css(&animation.easing),
        animation.delay_ms,
        animation.iterations,
        fill_mode_css(&animation.fill_mode)
    )
}

fn render_in_view_rules(out: &mut String, node: &PenNode) {
    let animations = animations_of(node);
    let list = animations
        .iter()
        .enumerate()
        .map(|(index, animation)| animation_css(node.id_str(), index, animation))
        .collect::<Vec<_>>()
        .join(", ");
    let states = animations
        .iter()
        .map(|animation| match animation.trigger {
            MotionTrigger::InView => "paused",
            _ => "running",
        })
        .collect::<Vec<_>>()
        .join(", ");
    let selector = selector(node.id_str());
    out.push_str(&format!(
        ":where(.{IN_VIEW_SCRIPT_CLASS}) {selector} {{\n  animation: {list};\n  animation-play-state: {states};\n}}\n"
    ));
    out.push_str(&format!(
        ":where(.{IN_VIEW_SCRIPT_CLASS}) {selector}.{IN_VIEW_CLASS} {{\n  animation-play-state: running;\n}}\n"
    ));
}

/// Declarations of the node's base rule: the transition and the animations
/// that do not wait for the node to be visible.
fn node_declarations(node: &PenNode) -> Vec<(&'static str, String)> {
    let mut declarations = Vec::new();
    if let Some(css) = node.motion_declarations().0.and_then(transition_css) {
        declarations.push(("transition", css));
    }
    let list = animations_of(node)
        .iter()
        .enumerate()
        .filter(|(_, animation)| animation.trigger != MotionTrigger::InView)
        .map(|(index, animation)| animation_css(node.id_str(), index, animation))
        .collect::<Vec<_>>()
        .join(", ");
    if !list.is_empty() {
        declarations.push(("animation", list));
    }
    declarations
}

/// CSS `transition` value: one `property duration easing` entry per CSS
/// property, comma-separated. `None` when the node lists only properties
/// CSS cannot transition.
fn transition_css(transition: &Transition) -> Option<String> {
    let properties: Vec<&'static str> = match &transition.properties {
        None => vec!["all"],
        Some(names) => {
            let mut css_names: Vec<&'static str> = Vec::new();
            for name in names {
                if let Some(css) = transition_property(name) {
                    if !css_names.contains(&css) {
                        css_names.push(css);
                    }
                }
            }
            css_names
        }
    };
    if properties.is_empty() {
        return None;
    }
    let easing = easing_to_css(&transition.easing);
    Some(
        properties
            .iter()
            .map(|property| format!("{property} {}ms {easing}", transition.duration_ms))
            .collect::<Vec<_>>()
            .join(", "),
    )
}

/// CSS property that carries a motion property. Both translate axes share
/// `translate`, both scale axes share `scale`, and rotation is `rotate`.
fn transition_property(name: &str) -> Option<&'static str> {
    match name {
        "opacity" => Some("opacity"),
        "translateX" | "translateY" => Some("translate"),
        "scaleX" | "scaleY" => Some("scale"),
        "rotation" => Some("rotate"),
        "fill" => Some("background-color"),
        "stroke" => Some("border-color"),
        "cornerRadius" => Some("border-radius"),
        _ => None,
    }
}

/// Stable selector attribute for an element with a motion declaration.
pub(super) fn data_attribute(node: &PenNode) -> String {
    let (transition, animations) = node.motion_declarations();
    if transition.is_none() && animations.is_none_or(Vec::is_empty) {
        return String::new();
    }
    let mut attribute = format!(
        " data-op-motion-node=\"{}\"",
        html_escape(&css_identifier(node.id_str()))
    );
    let in_view: Vec<(usize, &NodeAnimation)> = animations_of(node)
        .iter()
        .enumerate()
        .filter(|(_, animation)| animation.trigger == MotionTrigger::InView)
        .collect();
    if !in_view.is_empty() {
        // The script replays only the animations listed in
        // `data-op-in-view-repeat`; `data-op-in-view` says whether the node
        // keeps being observed after its first entry.
        let repeat_names: Vec<String> = in_view
            .iter()
            .filter(|(_, animation)| !animation.once)
            .map(|(index, _)| animation_name(node.id_str(), *index))
            .collect();
        let mode = if repeat_names.is_empty() {
            "once"
        } else {
            "repeat"
        };
        attribute.push_str(&format!(" data-op-in-view=\"{mode}\""));
        if !repeat_names.is_empty() {
            attribute.push_str(&format!(
                " data-op-in-view-repeat=\"{}\"",
                html_escape(&repeat_names.join(" "))
            ));
        }
    }
    attribute
}

/// One keyframe's declarations. Translate, rotate and scale use CSS's
/// individual transform properties, which compose in that order and never
/// reset or overwrite each other (or the authored node rotation, which the
/// element also carries as `rotate`).
fn keyframe_declarations(values: &BTreeMap<String, Value>) -> Vec<(String, String)> {
    let mut declarations = Vec::new();
    let (mut translate_x, mut translate_y) = (None, None);
    let (mut scale_x, mut scale_y) = (None, None);
    let mut rotation = None;
    for (property, value) in values {
        match property.as_str() {
            "translateX" => translate_x = Some(css_number(value, "px")),
            "translateY" => translate_y = Some(css_number(value, "px")),
            "scaleX" => scale_x = Some(css_number(value, "")),
            "scaleY" => scale_y = Some(css_number(value, "")),
            "rotation" => rotation = Some(css_number(value, "deg")),
            "opacity" => declarations.push(("opacity".to_string(), css_value(value))),
            "fill" => declarations.push(("background-color".to_string(), css_value(value))),
            "stroke" => declarations.push(("border-color".to_string(), css_value(value))),
            "cornerRadius" => {
                declarations.push(("border-radius".to_string(), css_number(value, "px")))
            }
            _ => {}
        }
    }
    if translate_x.is_some() || translate_y.is_some() {
        declarations.push((
            "translate".to_string(),
            format!(
                "{} {}",
                translate_x.as_deref().unwrap_or("0px"),
                translate_y.as_deref().unwrap_or("0px")
            ),
        ));
    }
    if let Some(rotation) = rotation {
        declarations.push(("rotate".to_string(), rotation));
    }
    if scale_x.is_some() || scale_y.is_some() {
        declarations.push((
            "scale".to_string(),
            format!(
                "{} {}",
                scale_x.as_deref().unwrap_or("1"),
                scale_y.as_deref().unwrap_or("1")
            ),
        ));
    }
    declarations
}

fn css_value(value: &Value) -> String {
    match value {
        Value::String(value) => value.clone(),
        Value::Number(value) => value.to_string(),
        Value::Bool(value) => value.to_string(),
        _ => String::new(),
    }
}

fn css_number(value: &Value, suffix: &str) -> String {
    match value.as_f64() {
        Some(number) => format!("{}{suffix}", fmt_num(number)),
        None => css_value(value),
    }
}

fn easing_to_css(easing: &Easing) -> String {
    match easing {
        Easing::Linear => "linear".to_string(),
        Easing::Ease => "ease".to_string(),
        Easing::EaseIn => "ease-in".to_string(),
        Easing::EaseOut => "ease-out".to_string(),
        Easing::EaseInOut => "ease-in-out".to_string(),
        Easing::Standard | Easing::Emphasized => "cubic-bezier(0.2,0,0,1)".to_string(),
        Easing::EmphasizedDecelerate => "cubic-bezier(0.05,0.7,0.1,1)".to_string(),
        Easing::EmphasizedAccelerate => "cubic-bezier(0.3,0,0.8,0.15)".to_string(),
        Easing::CubicBezier(x1, y1, x2, y2) => format!("cubic-bezier({},{},{},{})", x1, y1, x2, y2),
    }
}

/// `forwards` also shows the first keyframe during the delay (as Preview
/// does), so it is CSS `both`; `none` holds nothing after the end, which
/// is CSS `backwards`.
fn fill_mode_css(mode: &NodeAnimationFillMode) -> &'static str {
    match mode {
        NodeAnimationFillMode::Forwards => "both",
        NodeAnimationFillMode::None => "backwards",
    }
}

fn animation_name(node_id: &str, index: usize) -> String {
    format!("op-{}-{index}", css_identifier(node_id))
}

fn selector(node_id: &str) -> String {
    format!("[data-op-motion-node=\"{}\"]", css_identifier(node_id))
}

/// Maps a node id to a CSS identifier fragment; injective, because every escape starts with `_`
/// and `_` itself is always escaped, so two different ids can never share a selector or keyframe name.
fn css_identifier(value: &str) -> String {
    let mut identifier = String::new();
    for character in value.chars() {
        if character.is_ascii_alphanumeric() || character == '-' {
            identifier.push(character);
        } else {
            identifier.push_str(&format!("_{:x}_", u32::from(character)));
        }
    }
    if identifier.is_empty() {
        "node".to_string()
    } else {
        identifier
    }
}
