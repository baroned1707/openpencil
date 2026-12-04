//! CSS spelling of the shared auto-layout decisions for the HTML target.
//!
//! `layout_flow` decides what a node's layout is; this module only writes
//! it as CSS declarations. Design-token lengths (`$space-md`) are dropped:
//! the plain HTML target defines no CSS custom properties to point at.

use crate::layout_flow::{
    self, explicit_flex_direction, has_explicit_position, is_stack, Align, AxisSize,
    ContainerDisplay, Justify, Length, LimitKind, PaddingSpec, Parent,
};
use crate::{fmt_num, node_children, node_origin, node_size};
use jian_ops_schema::node::PenNode;

/// The padding of a `layout: "none"` frame, in pixels. The layout engine
/// places a stack child that has no authored x / y in the frame's content
/// box, so such a child starts inside this inset.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(super) struct Inset {
    top: f64,
    right: f64,
    bottom: f64,
    left: f64,
}

impl Inset {
    fn horizontal(self) -> f64 {
        self.left + self.right
    }

    fn vertical(self) -> f64 {
        self.top + self.bottom
    }
}

/// How an HTML element takes part in its parent's layout.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Placement {
    /// Everything is `position:absolute` at its authored x / y (the
    /// original output; used for Vue and Svelte and outside flex flows).
    Absolute,
    /// A child of an explicit `layout: "none"` frame: positioned like
    /// `Absolute`, but a `fill_container` axis is the parent's size
    /// (`100%`) instead of the `0px` the legacy output writes. A child
    /// without an authored x / y starts inside the frame's padding (`inset`)
    /// and a filling axis is the content box, as in the layout engine; a
    /// positioned child is measured from the frame's own origin and has no
    /// inset.
    ///
    /// Not mirrored: the frame's `alignItems` / `justifyContent` (the engine
    /// centres or end-aligns a child inside the content box; the export keeps
    /// it at the start) and a token padding.
    Stacked { inset: Inset },
    /// A node with no authored x / y inside an explicit flex container:
    /// it flows, so it carries no position of its own.
    Flow { horizontal: bool },
}

/// The placement a child gets inside `parent`: it flows only when the
/// parent is an explicit flex container and the child authored no x / y;
/// a child of a `layout: "none"` frame is stacked.
pub(super) fn child_placement(parent: &PenNode, child: &PenNode) -> Placement {
    match explicit_flex_direction(parent) {
        Some(horizontal) if !has_explicit_position(child) => Placement::Flow { horizontal },
        Some(_) => Placement::Absolute,
        None if is_stack(parent) => Placement::Stacked {
            inset: if has_explicit_position(child) {
                Inset::default()
            } else {
                stack_padding(parent)
            },
        },
        None => Placement::Absolute,
    }
}

/// The literal-pixel padding of a stack frame; a design token is dropped
/// like everywhere else in the HTML target.
fn stack_padding(stack: &PenNode) -> Inset {
    match layout_flow::container_flow(stack).map(|flow| flow.padding) {
        Some(PaddingSpec::Sides {
            top,
            right,
            bottom,
            left,
        }) => Inset {
            top,
            right,
            bottom,
            left,
        },
        _ => Inset::default(),
    }
}

/// A stacked node with a `fill_container` axis: that axis must be written
/// as the parent's size, so it cannot use the legacy fixed-pixel output.
fn fills_stack(node: &PenNode, placement: Option<Placement>) -> bool {
    matches!(placement, Some(Placement::Stacked { .. })) && {
        let size = layout_flow::box_size(node, Parent::Stack);
        size.width == AxisSize::FillFull || size.height == AxisSize::FillFull
    }
}

/// The inset of a stacked element (zero for every other placement).
fn stack_inset(placement: Option<Placement>) -> Inset {
    match placement {
        Some(Placement::Stacked { inset }) => inset,
        _ => Inset::default(),
    }
}

/// True when `geometry_declarations` writes the flow spelling (`box-sizing`
/// and the rest) instead of the original all-absolute one.
fn uses_flow_geometry(node: &PenNode, placement: Option<Placement>) -> bool {
    matches!(placement, Some(Placement::Flow { .. }))
        || (placement.is_some() && explicit_flex_direction(node).is_some())
        || fills_stack(node, placement)
}

/// The declaration that draws a node's stroke.
///
/// A CSS border takes layout space: with `box-sizing:border-box` it shrinks
/// the content box by twice its width and moves every flow child, while the
/// layout engine gives a stroke no space. On the flow path an element with
/// children therefore draws its stroke as an inset shadow (same line, same
/// radius, below the children like a border). Everything else keeps the
/// border; so does a leaf, whose box does not change and which an inset
/// shadow could not draw over an image.
///
/// A `stroke` motion property animates `border-color`, which an inset shadow
/// does not follow.
pub(super) fn stroke_declaration(
    node: &PenNode,
    placement: Option<Placement>,
    color: &str,
    width: f32,
) -> String {
    if uses_flow_geometry(node, placement) && !node_children(node).is_empty() {
        format!("box-shadow:inset 0 0 0 {width}px {color}")
    } else {
        format!("border:{width}px solid {color}")
    }
}

/// Position, size and flex declarations (`name:value`) of one element.
/// `placement` is `None` for the original all-absolute output. The HTML
/// target joins them with `;`; the React target spells the same
/// declarations as a style object.
pub(super) fn geometry_declarations(node: &PenNode, placement: Option<Placement>) -> Vec<String> {
    let flow_parent = match placement {
        Some(Placement::Flow { horizontal }) => Some(Parent::Flex { horizontal }),
        _ => None,
    };
    let flex_container = placement.is_some() && explicit_flex_direction(node).is_some();
    let inset = stack_inset(placement);
    if flow_parent.is_none() && !flex_container && !fills_stack(node, placement) {
        let (x, y) = node_origin(node);
        let (w, h) = node_size(node);
        return vec![
            "position:absolute".to_string(),
            format!("left:{}px", fmt_num(x + inset.left)),
            format!("top:{}px", fmt_num(y + inset.top)),
            format!("width:{}px", fmt_num(w)),
            format!("height:{}px", fmt_num(h)),
        ];
    }
    let mut declarations = Vec::new();
    if flow_parent.is_none() {
        let (x, y) = node_origin(node);
        declarations.push("position:absolute".to_string());
        declarations.push(format!("left:{}px", fmt_num(x + inset.left)));
        declarations.push(format!("top:{}px", fmt_num(y + inset.top)));
    } else if !node_children(node).is_empty() {
        // A flowing element is static, so its positioned children need it
        // as their containing block.
        declarations.push("position:relative".to_string());
    }
    let mut sizes = size_declarations(node, flow_parent.unwrap_or(Parent::Stack), inset);
    if sizes.is_empty() && matches!(node, PenNode::Line(_) | PenNode::Ref(_)) {
        // Lines and unresolved refs carry no width / height sizing.
        let (w, h) = node_size(node);
        sizes = vec![
            format!("width:{}px", fmt_num(w)),
            format!("height:{}px", fmt_num(h)),
        ];
    }
    declarations.extend(sizes);
    // Layout sizes include padding and border, as in the layout engine.
    declarations.push("box-sizing:border-box".to_string());
    if flex_container {
        declarations.extend(container_declarations(node));
    }
    declarations
}

/// Width, height, `flex-shrink` and min / max declarations of a node. A
/// stacked axis that fills is the parent's size minus the `inset` it starts
/// after.
fn size_declarations(node: &PenNode, parent: Parent, inset: Inset) -> Vec<String> {
    let size = layout_flow::box_size(node, parent);
    let mut out = Vec::new();
    for (horizontal, axis) in [(true, &size.width), (false, &size.height)] {
        let (name, min, taken) = if horizontal {
            ("width", "min-width", inset.horizontal())
        } else {
            ("height", "min-height", inset.vertical())
        };
        match axis {
            AxisSize::Px(n) => out.push(format!("{name}:{}px", fmt_num(*n))),
            AxisSize::FillMain => {
                // The layout engine grows a fill_container HEIGHT from its
                // content height (flex-grow with an auto basis), while a
                // fill_container WIDTH shares the free width equally.
                let basis = if horizontal { "0%" } else { "auto" };
                out.push(format!("flex:1 1 {basis}"));
                out.push(format!("{min}:0"));
            }
            AxisSize::FillCross => out.push("align-self:stretch".into()),
            AxisSize::FillFull if taken == 0.0 => out.push(format!("{name}:100%")),
            AxisSize::FillFull => out.push(format!("{name}:calc(100% - {}px)", fmt_num(taken))),
            AxisSize::Token(_) | AxisSize::Hug => {}
        }
    }
    // The layout engine never shrinks an item whose main-axis size is a
    // number, even when the other axis is not fixed.
    if size.shrink_fixed || size.main_axis_fixed {
        out.push("flex-shrink:0".into());
    }
    for limit in &size.limits {
        let name = match limit.kind {
            LimitKind::MinWidth => "min-width",
            LimitKind::MaxWidth => "max-width",
            LimitKind::MinHeight => "min-height",
            LimitKind::MaxHeight => "max-height",
        };
        out.push(format!("{name}:{}px", fmt_num(limit.value)));
    }
    out
}

/// `display:flex` and spacing declarations of an auto-layout container,
/// plus `overflow:hidden` for `clipContent`.
fn container_declarations(node: &PenNode) -> Vec<String> {
    let Some(flow) = layout_flow::container_flow(node) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if let ContainerDisplay::Flex {
        horizontal,
        align,
        justify,
        gap,
    } = &flow.display
    {
        out.push("display:flex".into());
        if !horizontal {
            out.push("flex-direction:column".into());
        }
        out.push(format!("align-items:{}", align_value(*align)));
        if let Some(justify) = justify {
            out.push(format!("justify-content:{}", justify_value(*justify)));
        }
        if let Some(Length::Px(gap)) = gap {
            out.push(format!("gap:{}px", fmt_num(*gap)));
        }
    }
    if let PaddingSpec::Sides {
        top,
        right,
        bottom,
        left,
    } = flow.padding
    {
        if let Some(padding) = padding_value(top, right, bottom, left) {
            out.push(format!("padding:{padding}"));
        }
    }
    if flow.clip {
        out.push("overflow:hidden".into());
    }
    out
}

fn align_value(value: Align) -> &'static str {
    match value {
        Align::Start => "flex-start",
        Align::Center => "center",
        Align::End => "flex-end",
        Align::Stretch => "stretch",
    }
}

fn justify_value(value: Justify) -> &'static str {
    match value {
        Justify::Center => "center",
        Justify::End => "flex-end",
        Justify::SpaceBetween => "space-between",
        Justify::SpaceAround => "space-around",
    }
}

/// CSS `padding` shorthand in its shortest form, or `None` when all four
/// sides are zero.
fn padding_value(top: f64, right: f64, bottom: f64, left: f64) -> Option<String> {
    if [top, right, bottom, left].iter().all(|side| *side == 0.0) {
        return None;
    }
    let px = |value: f64| format!("{}px", fmt_num(value));
    Some(if top == right && right == bottom && bottom == left {
        px(top)
    } else if top == bottom && left == right {
        format!("{} {}", px(top), px(left))
    } else {
        format!("{} {} {} {}", px(top), px(right), px(bottom), px(left))
    })
}
