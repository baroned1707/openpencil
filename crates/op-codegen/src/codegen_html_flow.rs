//! CSS spelling of the shared auto-layout decisions for the HTML target.
//!
//! `layout_flow` decides what a node's layout is; this module only writes
//! it as CSS declarations. Design-token lengths (`$space-md`) are dropped:
//! the plain HTML target defines no CSS custom properties to point at.

use crate::fmt_num;
use crate::layout_flow::{
    self, Align, AxisSize, ContainerDisplay, Justify, Length, LimitKind, PaddingSpec, Parent,
};
use jian_ops_schema::node::PenNode;

/// How an HTML element takes part in its parent's layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Placement {
    /// Everything is `position:absolute` at its authored x / y (the
    /// original output; used for Vue and Svelte and outside flex flows).
    Absolute,
    /// A node with no authored x / y inside an explicit flex container:
    /// it flows, so it carries no position of its own.
    Flow { horizontal: bool },
}

/// Width, height, `flex-shrink` and min / max declarations of a node.
pub(super) fn size_declarations(node: &PenNode, parent: Parent) -> Vec<String> {
    let size = layout_flow::box_size(node, parent);
    let mut out = Vec::new();
    for (horizontal, axis) in [(true, &size.width), (false, &size.height)] {
        let (name, min) = if horizontal {
            ("width", "min-width")
        } else {
            ("height", "min-height")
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
            AxisSize::FillFull => out.push(format!("{name}:100%")),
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
pub(super) fn container_declarations(node: &PenNode) -> Vec<String> {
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
