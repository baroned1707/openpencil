//! Node → Tailwind utility-class mapping for the `react-tailwind` target:
//! placement, box sizing, flex layout, colours, borders, radii, effects
//! and typography. Pure functions over one node plus the parent's layout
//! kind; the emission context only records which design tokens were
//! referenced so the theme files bind exactly those.

use jian_ops_schema::node::text::{FontStyleKind, FontWeight, TextAlign, TextNode};
use jian_ops_schema::node::{CornerRadius, NumberOrExpression, PenNode};
use jian_ops_schema::style::{PenEffect, PenFill, PenStroke, StrokeThickness};
use op_editor_core::pen_node_ext::PenNodeExt;

use super::scale::{self, px, spacing};
use super::Ctx;
use crate::fmt_num;
use crate::layout_flow::{
    self, Align, AxisSize, ContainerDisplay, Justify, Length, LimitKind, PaddingSpec,
};
use crate::layout_flow::{has_explicit_position, is_class_ident, token_name};

pub(super) use crate::layout_flow::Parent;

/// Ordered, de-duplicated class list.
#[derive(Debug, Default, Clone)]
pub(super) struct Classes(Vec<String>);

impl Classes {
    pub(super) fn push(&mut self, class: impl Into<String>) {
        let class = class.into();
        if !class.is_empty() && !self.0.contains(&class) {
            self.0.push(class);
        }
    }

    pub(super) fn push_opt(&mut self, class: Option<impl Into<String>>) {
        if let Some(class) = class {
            self.push(class);
        }
    }

    pub(super) fn extend(&mut self, other: Classes) {
        for class in other.0 {
            self.push(class);
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// ` className="…"` attribute (leading space), or empty.
    pub(super) fn attr(&self) -> String {
        if self.0.is_empty() {
            String::new()
        } else {
            format!(" className=\"{}\"", self.0.join(" "))
        }
    }
}

// --- Accessors -------------------------------------------------------

pub(super) fn fills(node: &PenNode) -> Option<&[PenFill]> {
    let fills = match node {
        PenNode::Frame(n) => n.container.fill.as_ref(),
        PenNode::Group(n) => n.container.fill.as_ref(),
        PenNode::Rectangle(n) => n.container.fill.as_ref(),
        PenNode::Ellipse(n) => n.fill.as_ref(),
        PenNode::Polygon(n) => n.fill.as_ref(),
        PenNode::Path(n) => n.fill.as_ref(),
        PenNode::Text(n) => n.fill.as_ref(),
        PenNode::TextInput(n) => n.fill.as_ref(),
        PenNode::IconFont(n) => n.fill.as_ref(),
        PenNode::TextArea(n) => n.fill.as_ref(),
        PenNode::Select(n) => n.fill.as_ref(),
        PenNode::Switch(n) => n.fill.as_ref(),
        PenNode::Checkbox(n) => n.fill.as_ref(),
        PenNode::Slider(n) => n.fill.as_ref(),
        PenNode::RadioGroup(n) => n.fill.as_ref(),
        PenNode::NumberInput(n) => n.fill.as_ref(),
        PenNode::Progress(n) => n.fill.as_ref(),
        PenNode::Tabs(n) => n.fill.as_ref(),
        PenNode::Line(_) | PenNode::Image(_) | PenNode::Ref(_) => None,
    };
    fills.map(Vec::as_slice)
}

pub(super) fn stroke(node: &PenNode) -> Option<&PenStroke> {
    match node {
        PenNode::Frame(n) => n.container.stroke.as_ref(),
        PenNode::Group(n) => n.container.stroke.as_ref(),
        PenNode::Rectangle(n) => n.container.stroke.as_ref(),
        PenNode::Ellipse(n) => n.stroke.as_ref(),
        PenNode::Polygon(n) => n.stroke.as_ref(),
        PenNode::Path(n) => n.stroke.as_ref(),
        PenNode::Line(n) => n.stroke.as_ref(),
        PenNode::TextInput(n) => n.stroke.as_ref(),
        PenNode::IconFont(n) => n.stroke.as_ref(),
        PenNode::TextArea(n) => n.stroke.as_ref(),
        PenNode::Select(n) => n.stroke.as_ref(),
        PenNode::Switch(n) => n.stroke.as_ref(),
        PenNode::Checkbox(n) => n.stroke.as_ref(),
        PenNode::Slider(n) => n.stroke.as_ref(),
        PenNode::RadioGroup(n) => n.stroke.as_ref(),
        PenNode::NumberInput(n) => n.stroke.as_ref(),
        PenNode::Progress(n) => n.stroke.as_ref(),
        PenNode::Tabs(n) => n.stroke.as_ref(),
        PenNode::Text(_) | PenNode::Image(_) | PenNode::Ref(_) => None,
    }
}

fn effects(node: &PenNode) -> Option<&[PenEffect]> {
    let effects = match node {
        PenNode::Frame(n) => n.container.effects.as_ref(),
        PenNode::Group(n) => n.container.effects.as_ref(),
        PenNode::Rectangle(n) => n.container.effects.as_ref(),
        PenNode::Ellipse(n) => n.effects.as_ref(),
        PenNode::Polygon(n) => n.effects.as_ref(),
        PenNode::Path(n) => n.effects.as_ref(),
        PenNode::Line(n) => n.effects.as_ref(),
        PenNode::Text(n) => n.effects.as_ref(),
        PenNode::Image(n) => n.effects.as_ref(),
        PenNode::TextInput(n) => n.effects.as_ref(),
        PenNode::TextArea(n) => n.effects.as_ref(),
        PenNode::Select(n) => n.effects.as_ref(),
        PenNode::Switch(n) => n.effects.as_ref(),
        PenNode::Checkbox(n) => n.effects.as_ref(),
        PenNode::Slider(n) => n.effects.as_ref(),
        PenNode::RadioGroup(n) => n.effects.as_ref(),
        PenNode::NumberInput(n) => n.effects.as_ref(),
        PenNode::Progress(n) => n.effects.as_ref(),
        PenNode::Tabs(n) => n.effects.as_ref(),
        PenNode::IconFont(_) | PenNode::Ref(_) => None,
    };
    effects.map(Vec::as_slice)
}

fn corner_radius(node: &PenNode) -> Option<CornerRadius> {
    let uniform = |r: Option<f64>| r.map(CornerRadius::Uniform);
    match node {
        PenNode::Frame(n) => n.container.corner_radius.clone(),
        PenNode::Group(n) => n.container.corner_radius.clone(),
        PenNode::Rectangle(n) => n.container.corner_radius.clone(),
        PenNode::Polygon(n) => uniform(n.corner_radius),
        PenNode::Image(n) => n.corner_radius.clone(),
        PenNode::TextInput(n) => n.corner_radius.clone(),
        PenNode::TextArea(n) => n.corner_radius.clone(),
        PenNode::Select(n) => n.corner_radius.clone(),
        PenNode::Switch(n) => n.corner_radius.clone(),
        PenNode::Checkbox(n) => n.corner_radius.clone(),
        PenNode::Slider(n) => n.corner_radius.clone(),
        PenNode::RadioGroup(n) => n.corner_radius.clone(),
        PenNode::NumberInput(n) => n.corner_radius.clone(),
        PenNode::Progress(n) => n.corner_radius.clone(),
        PenNode::Tabs(n) => n.corner_radius.clone(),
        _ => None,
    }
}

/// `var(--token)` for arbitrary values; records the token as used.
fn var_ref(ctx: &mut Ctx, name: &str) -> String {
    ctx.tokens.insert(name.to_string());
    format!("var(--{name})")
}

// --- Colour ---------------------------------------------------------

/// CSS colour value usable inside an arbitrary Tailwind value (no
/// spaces); `$token` refs become `var(--token)`.
pub(super) fn css_color(ctx: &mut Ctx, color: &str) -> Option<String> {
    let color = color.trim();
    if let Some(name) = token_name(color) {
        return is_class_ident(name).then(|| var_ref(ctx, name));
    }
    if color.is_empty() || color.contains(['[', ']', '"', '\'', '`', '{', '}']) {
        return None;
    }
    Some(
        color
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect::<String>()
            .to_ascii_lowercase(),
    )
}

/// A colour utility: `bg-primary`, `text-muted-foreground/50`,
/// `border-[#e4e4e7]`, `bg-white`.
pub(super) fn color_class(
    ctx: &mut Ctx,
    prefix: &str,
    color: &str,
    alpha: Option<f32>,
) -> Option<String> {
    let suffix = alpha.map(scale::color_alpha_suffix).unwrap_or_default();
    let trimmed = color.trim();
    if let Some(name) = token_name(trimmed) {
        if is_class_ident(name) {
            ctx.tokens.insert(name.to_string());
            return Some(format!("{prefix}-{name}{suffix}"));
        }
        return None;
    }
    let value = css_color(ctx, trimmed)?;
    let named = match value.as_str() {
        "transparent" => Some("transparent"),
        "#fff" | "#ffffff" | "#ffffffff" | "white" => Some("white"),
        "#000" | "#000000" | "#000000ff" | "black" => Some("black"),
        _ => None,
    };
    if let Some(named) = named {
        return Some(format!("{prefix}-{named}{suffix}"));
    }
    if value.starts_with('#') || value.starts_with("rgb") || value.starts_with("hsl") {
        Some(format!("{prefix}-[{value}]{suffix}"))
    } else {
        Some(format!("{prefix}-[color:{value}]{suffix}"))
    }
}

fn gradient_stops(ctx: &mut Ctx, stops: &[jian_ops_schema::style::GradientStop]) -> String {
    stops
        .iter()
        .filter_map(|stop| {
            let color = css_color(ctx, &stop.color)?;
            let offset = fmt_num((f64::from(stop.offset) * 1000.0).round() / 10.0);
            Some(format!("{color}_{offset}%"))
        })
        .collect::<Vec<_>>()
        .join(",")
}

/// Background utilities for the first paintable fill.
fn background(ctx: &mut Ctx, node: &PenNode, classes: &mut Classes) {
    let Some(fills) = fills(node) else {
        return;
    };
    for fill in fills {
        match fill {
            PenFill::Solid(body) => {
                classes.push_opt(color_class(ctx, "bg", &body.color, body.opacity));
                return;
            }
            PenFill::LinearGradient(body) if body.stops.len() >= 2 => {
                // `.op` angles run clockwise from +x (0° = left→right);
                // CSS angles run clockwise from +y-up (90° = left→right).
                let css_angle = (f64::from(body.angle.unwrap_or(0.0)) + 90.0).rem_euclid(360.0);
                let stops = gradient_stops(ctx, &body.stops);
                classes.push(format!(
                    "bg-[linear-gradient({}deg,{stops})]",
                    fmt_num((css_angle * 100.0).round() / 100.0)
                ));
                return;
            }
            PenFill::RadialGradient(body) if body.stops.len() >= 2 => {
                let cx = fmt_num((f64::from(body.cx.unwrap_or(0.5)) * 1000.0).round() / 10.0);
                let cy = fmt_num((f64::from(body.cy.unwrap_or(0.5)) * 1000.0).round() / 10.0);
                let stops = gradient_stops(ctx, &body.stops);
                classes.push(format!(
                    "bg-[radial-gradient(circle_at_{cx}%_{cy}%,{stops})]"
                ));
                return;
            }
            PenFill::Image(body) => {
                let url: &str = body.url.as_ref();
                if !url.is_empty()
                    && !url.starts_with("data:")
                    && !url.contains(|c: char| c.is_whitespace() || "'\"()[]".contains(c))
                {
                    classes.push(format!("bg-[url('{url}')]"));
                    classes.push("bg-cover");
                    classes.push("bg-center");
                }
                return;
            }
            _ => {}
        }
    }
}

/// First solid fill colour → `text-*` (text / icon foreground).
pub(super) fn foreground(ctx: &mut Ctx, node: &PenNode) -> Option<String> {
    fills(node)?.iter().find_map(|fill| match fill {
        PenFill::Solid(body) => color_class(ctx, "text", &body.color, body.opacity),
        _ => None,
    })
}

// --- Placement, sizing, layout ----------------------------------------

/// Absolute placement / stack-cell classes relative to the parent.
pub(super) fn placement(node: &PenNode, parent: Parent, classes: &mut Classes) {
    if parent == Parent::Root {
        return;
    }
    if has_explicit_position(node) {
        let base = node.base();
        classes.push("absolute");
        classes.push(spacing("left", base.x.unwrap_or(0.0)));
        classes.push(spacing("top", base.y.unwrap_or(0.0)));
    } else if parent == Parent::Stack {
        classes.push("col-start-1");
        classes.push("row-start-1");
    }
}

/// Width / height classes for one axis.
fn axis_classes(ctx: &mut Ctx, axis: &str, size: &AxisSize, classes: &mut Classes) {
    let horizontal_axis = axis == "w";
    match size {
        AxisSize::Px(n) => classes.push(spacing(axis, *n)),
        AxisSize::FillMain => {
            classes.push("flex-1");
            classes.push(if horizontal_axis {
                "min-w-0"
            } else {
                "min-h-0"
            });
        }
        AxisSize::FillCross => classes.push("self-stretch"),
        AxisSize::FillFull => classes.push(format!("{axis}-full")),
        AxisSize::Token(name) => {
            let value = var_ref(ctx, name);
            classes.push(format!("{axis}-[{value}]"));
        }
        AxisSize::Hug => {}
    }
}

/// Width / height / limits, honouring text growth modes.
pub(super) fn size(ctx: &mut Ctx, node: &PenNode, parent: Parent, classes: &mut Classes) {
    let size = layout_flow::box_size(node, parent);
    axis_classes(ctx, "w", &size.width, classes);
    axis_classes(ctx, "h", &size.height, classes);
    if size.shrink_fixed {
        classes.push("shrink-0");
    }
    for limit in &size.limits {
        let prefix = match limit.kind {
            LimitKind::MinWidth => "min-w",
            LimitKind::MaxWidth => "max-w",
            LimitKind::MinHeight => "min-h",
            LimitKind::MaxHeight => "max-h",
        };
        classes.push(format!("{prefix}-[{}]", px(limit.value)));
    }
}

/// The layout kind this container imposes on its children.
pub(super) fn child_parent_kind(node: &PenNode) -> Parent {
    layout_flow::child_parent_kind(node)
}

/// Flex / grid / padding / overflow classes for a container.
pub(super) fn layout(ctx: &mut Ctx, node: &PenNode, classes: &mut Classes) {
    let Some(flow) = layout_flow::container_flow(node) else {
        return;
    };
    if flow.relative {
        classes.push("relative");
    }
    match &flow.display {
        ContainerDisplay::Block => {}
        ContainerDisplay::Grid => classes.push("grid"),
        ContainerDisplay::Flex {
            horizontal,
            align,
            justify,
            gap,
        } => {
            classes.push("flex");
            if !horizontal {
                classes.push("flex-col");
            }
            classes.push(align_class(*align));
            classes.push_opt(justify.map(justify_class));
            match gap {
                Some(Length::Px(g)) => classes.push(spacing("gap", *g)),
                Some(Length::Token(name)) => {
                    let value = var_ref(ctx, name);
                    classes.push(format!("gap-[{value}]"));
                }
                None => {}
            }
        }
    }
    padding(ctx, &flow.padding, classes);
    if flow.clip {
        classes.push("overflow-hidden");
    }
}

fn justify_class(value: Justify) -> &'static str {
    match value {
        Justify::Center => "justify-center",
        Justify::End => "justify-end",
        Justify::SpaceBetween => "justify-between",
        Justify::SpaceAround => "justify-around",
    }
}

fn align_class(value: Align) -> &'static str {
    match value {
        Align::Center => "items-center",
        Align::End => "items-end",
        Align::Stretch => "items-stretch",
        Align::Start => "items-start",
    }
}

fn padding(ctx: &mut Ctx, value: &PaddingSpec, classes: &mut Classes) {
    let (t, r, b, l) = match value {
        PaddingSpec::None => return,
        PaddingSpec::Sides {
            top,
            right,
            bottom,
            left,
        } => (*top, *right, *bottom, *left),
        PaddingSpec::Token(name) => {
            let value = var_ref(ctx, name);
            classes.push(format!("p-[{value}]"));
            return;
        }
    };
    if t == r && r == b && b == l {
        if t != 0.0 {
            classes.push(spacing("p", t));
        }
        return;
    }
    if t == b && l == r {
        if t != 0.0 {
            classes.push(spacing("py", t));
        }
        if l != 0.0 {
            classes.push(spacing("px", l));
        }
        return;
    }
    for (prefix, value) in [("pt", t), ("pr", r), ("pb", b), ("pl", l)] {
        if value != 0.0 {
            classes.push(spacing(prefix, value));
        }
    }
}

// --- Visuals ----------------------------------------------------------

/// Fill, border, radius, effects, opacity and transform classes.
pub(super) fn visuals(ctx: &mut Ctx, node: &PenNode, classes: &mut Classes) {
    if !matches!(
        node,
        PenNode::Text(_) | PenNode::IconFont(_) | PenNode::Path(_)
    ) {
        background(ctx, node, classes);
    }
    border(ctx, node, classes);
    if matches!(node, PenNode::Ellipse(_)) {
        classes.push("rounded-full");
    } else {
        radius(ctx, node, classes);
    }
    shadow_and_blur(ctx, node, classes);
    let base = node.base();
    if let Some(NumberOrExpression::Number(o)) = &base.opacity {
        classes.push_opt(scale::opacity(*o));
    }
    if let Some(rotation) = base.rotation {
        classes.push_opt(scale::rotate(rotation));
    }
    if base.flip_x == Some(true) {
        classes.push("-scale-x-100");
    }
    if base.flip_y == Some(true) {
        classes.push("-scale-y-100");
    }
}

fn border(ctx: &mut Ctx, node: &PenNode, classes: &mut Classes) {
    let Some(stroke) = stroke(node) else {
        return;
    };
    if matches!(node, PenNode::Path(_) | PenNode::Line(_)) {
        return;
    }
    let color = stroke.fill.as_ref().and_then(|fills| {
        fills.iter().find_map(|f| match f {
            PenFill::Solid(body) => Some((body.color.clone(), body.opacity)),
            _ => None,
        })
    });
    let sides: [(&str, f32); 4] = match &stroke.thickness {
        StrokeThickness::Uniform(w) => [("t", *w), ("r", *w), ("b", *w), ("l", *w)],
        StrokeThickness::PerSide([t, r, b, l]) => [("t", *t), ("r", *r), ("b", *b), ("l", *l)],
        StrokeThickness::Sided(s) => [
            ("t", s.top.unwrap_or(0.0)),
            ("r", s.right.unwrap_or(0.0)),
            ("b", s.bottom.unwrap_or(0.0)),
            ("l", s.left.unwrap_or(0.0)),
        ],
    };
    let uniform = sides.iter().all(|(_, w)| *w == sides[0].1);
    let mut any = false;
    if uniform {
        if let Some(class) = scale::border_width("", f64::from(sides[0].1)) {
            classes.push(class);
            any = true;
        }
    } else {
        for (side, width) in sides {
            if let Some(class) = scale::border_width(side, f64::from(width)) {
                classes.push(class);
                any = true;
            }
        }
    }
    if !any {
        return;
    }
    if let Some((color, alpha)) = color {
        classes.push_opt(color_class(ctx, "border", &color, alpha));
    }
    if stroke.dash_pattern.as_ref().is_some_and(|d| !d.is_empty()) {
        classes.push("border-dashed");
    }
}

fn radius(ctx: &mut Ctx, node: &PenNode, classes: &mut Classes) {
    match corner_radius(node) {
        Some(CornerRadius::Uniform(r)) => classes.push_opt(ctx.radius.class("", r)),
        Some(CornerRadius::PerCorner([tl, tr, br, bl])) => {
            if tl == tr && tr == br && br == bl {
                classes.push_opt(ctx.radius.class("", tl));
            } else {
                for (corner, value) in [("tl", tl), ("tr", tr), ("br", br), ("bl", bl)] {
                    classes.push_opt(ctx.radius.class(corner, value));
                }
            }
        }
        // An unresolved `$variable` radius has no fixed utility class.
        Some(CornerRadius::Expression(_)) | None => {}
    }
}

fn shadow_and_blur(ctx: &mut Ctx, node: &PenNode, classes: &mut Classes) {
    let Some(effects) = effects(node) else {
        return;
    };
    let mut shadows = Vec::new();
    for effect in effects {
        match effect {
            PenEffect::Shadow(s) if s.visible != Some(false) => {
                let Some(color) = css_color(ctx, &s.color) else {
                    continue;
                };
                let inset = if s.inner == Some(true) { "inset_" } else { "" };
                shadows.push(format!(
                    "{inset}{}_{}_{}_{}_{color}",
                    px(f64::from(s.offset_x)),
                    px(f64::from(s.offset_y)),
                    px(f64::from(s.blur)),
                    px(f64::from(s.spread)),
                ));
            }
            PenEffect::Blur(b) if b.visible != Some(false) && b.radius > 0.0 => {
                classes.push(format!("blur-[{}]", px(f64::from(b.radius))));
            }
            PenEffect::BackgroundBlur(b) if b.visible != Some(false) && b.radius > 0.0 => {
                classes.push(format!("backdrop-blur-[{}]", px(f64::from(b.radius))));
            }
            _ => {}
        }
    }
    if !shadows.is_empty() {
        classes.push(format!("shadow-[{}]", shadows.join(",")));
    }
}

// --- Typography -------------------------------------------------------

/// Font / colour / decoration classes for a text node.
pub(super) fn typography(ctx: &mut Ctx, text: &TextNode, node: &PenNode, classes: &mut Classes) {
    if let Some(family) = text.font_family.as_deref() {
        classes.push_opt(font_family(ctx, family));
    }
    if let Some(size) = text.font_size_px().filter(|s| s.is_finite() && *s > 0.0) {
        classes.push(scale::font_size(size));
    }
    match &text.font_weight {
        Some(FontWeight::Number(w)) => classes.push_opt(scale::font_weight(*w)),
        Some(FontWeight::Keyword(k)) => classes.push_opt(scale::font_weight_keyword(k)),
        None => {}
    }
    if let Some(lh) = text.line_height {
        classes.push_opt(scale::leading(lh));
    }
    if let Some(ls) = text.letter_spacing.filter(|v| v.is_finite() && *v != 0.0) {
        classes.push(format!("tracking-[{}]", px(ls)));
    }
    classes.push_opt(match text.text_align {
        Some(TextAlign::Center) => Some("text-center"),
        Some(TextAlign::Right) => Some("text-right"),
        Some(TextAlign::Justify) => Some("text-justify"),
        Some(TextAlign::Left) | None => None,
    });
    if text.font_style == Some(FontStyleKind::Italic) {
        classes.push("italic");
    }
    if text.underline == Some(true) {
        classes.push("underline");
    }
    if text.strikethrough == Some(true) {
        classes.push("line-through");
    }
    classes.push_opt(foreground(ctx, node));
}

/// `font-['Inter']`, or `font-[family-name:var(--font-sans)]` for a
/// token (the type hint keeps Tailwind from reading it as a weight).
pub(super) fn font_family(ctx: &mut Ctx, family: &str) -> Option<String> {
    if let Some(name) = token_name(family) {
        return is_class_ident(name).then(|| format!("font-[family-name:{}]", var_ref(ctx, name)));
    }
    let family = family.trim();
    if family.is_empty() || family.contains(['\'', '"', '[', ']', '{', '}', '\\']) {
        return None;
    }
    Some(format!("font-['{}']", family.replace(' ', "_")))
}
