//! Auto-layout decisions shared by the deterministic code targets.
//!
//! The `.op` auto-layout model (`layout`, `gap`, `padding`,
//! `justifyContent`, `alignItems`, `fill_container` / `fit_content`
//! sizing, limits, text growth) is resolved here into plain typed values.
//! Each target then renders those values in its own syntax: the
//! `react-tailwind` target as utility classes on the spacing scale, the
//! HTML target as CSS declarations. Nothing in this module knows about a
//! CSS or Tailwind spelling, so a decision (for example "this axis is the
//! flex main axis, so the node grows") is made once.

use jian_ops_schema::node::container::{AlignItems, ContainerProps, JustifyContent, LayoutMode};
use jian_ops_schema::node::text::{TextGrowth, TextNode};
use jian_ops_schema::node::{NumberOrExpression, Padding, PenNode};
use jian_ops_schema::sizing::{SizeLimits, SizingBehavior, SizingKeyword};
use op_editor_core::pen_node_ext::PenNodeExt;

/// How the parent lays this node out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Parent {
    /// A top-level node: canvas coordinates are not page layout.
    Root,
    /// A flex container (`horizontal == false` is a column).
    Flex { horizontal: bool },
    /// A `layout: "none"` stack (single-cell grid).
    Stack,
}

// --- Accessors -------------------------------------------------------

pub(crate) fn container(node: &PenNode) -> Option<&ContainerProps> {
    match node {
        PenNode::Frame(n) => Some(&n.container),
        PenNode::Group(n) => Some(&n.container),
        PenNode::Rectangle(n) => Some(&n.container),
        _ => None,
    }
}

type Sizing<'a> = (
    Option<&'a SizingBehavior>,
    Option<&'a SizingBehavior>,
    Option<&'a SizeLimits>,
);

fn sizing(node: &PenNode) -> Sizing<'_> {
    macro_rules! leaf {
        ($n:expr) => {
            ($n.width.as_ref(), $n.height.as_ref(), Some(&$n.limits))
        };
    }
    match node {
        PenNode::Frame(n) => leaf!(n.container),
        PenNode::Group(n) => leaf!(n.container),
        PenNode::Rectangle(n) => leaf!(n.container),
        PenNode::Ellipse(n) => leaf!(n),
        PenNode::Polygon(n) => leaf!(n),
        PenNode::Path(n) => leaf!(n),
        PenNode::Text(n) => leaf!(n),
        PenNode::TextInput(n) => leaf!(n),
        PenNode::Image(n) => leaf!(n),
        PenNode::IconFont(n) => leaf!(n),
        PenNode::TextArea(n) => leaf!(n),
        PenNode::Select(n) => leaf!(n),
        PenNode::Switch(n) => leaf!(n),
        PenNode::Checkbox(n) => leaf!(n),
        PenNode::Slider(n) => leaf!(n),
        PenNode::RadioGroup(n) => leaf!(n),
        PenNode::NumberInput(n) => leaf!(n),
        PenNode::Progress(n) => leaf!(n),
        PenNode::Tabs(n) => leaf!(n),
        PenNode::Line(_) | PenNode::Ref(_) => (None, None, None),
    }
}

/// True when the node carries an authored `x`/`y` — the layout engine
/// positions such nodes absolutely inside any parent.
pub(crate) fn has_explicit_position(node: &PenNode) -> bool {
    let base = node.base();
    base.x.is_some() || base.y.is_some()
}

/// A `$token` / `$--token` reference → the bare token name (`primary`).
pub(crate) fn token_name(value: &str) -> Option<&str> {
    let name = value.trim().strip_prefix('$')?.trim_start_matches('-');
    (!name.is_empty()).then_some(name)
}

pub(crate) fn is_class_ident(name: &str) -> bool {
    name.chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Bare token name of an expression-valued length, when it is a plain
/// `$token` reference that can be spelled as a CSS custom property.
fn length_token(expression: &str) -> Option<String> {
    let name = token_name(expression)?;
    is_class_ident(name).then(|| name.to_string())
}

// --- Containers -------------------------------------------------------

/// A length in the layout: a literal pixel value or a design token.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Length {
    Px(f64),
    /// Bare token name (`space-4`), resolved by the target.
    Token(String),
}

/// Cross-axis alignment, spelled out because the layout engine and CSS
/// disagree on the default (start vs stretch).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Align {
    Start,
    Center,
    End,
    Stretch,
}

/// Main-axis distribution. `Start` is the CSS default and is not listed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Justify {
    Center,
    End,
    SpaceBetween,
    SpaceAround,
}

/// Padding as resolved from the 1 / 2 / 4-value or expression forms.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum PaddingSpec {
    None,
    /// Top, right, bottom, left in pixels.
    Sides {
        top: f64,
        right: f64,
        bottom: f64,
        left: f64,
    },
    Token(String),
}

/// What a container does with its children.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ContainerDisplay {
    /// Children are not flowed (all positioned, or no flow children).
    Block,
    /// Flow children share one grid cell (`layout: "none"`).
    Grid,
    Flex {
        horizontal: bool,
        align: Align,
        justify: Option<Justify>,
        gap: Option<Length>,
    },
}

/// A container's layout, resolved.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ContainerFlow {
    /// Children are positioned against this container.
    pub relative: bool,
    pub display: ContainerDisplay,
    pub padding: PaddingSpec,
    pub clip: bool,
}

/// The layout kind this container imposes on its children, as the layout
/// engine reads it: an absent `layout` is a flex row.
pub(crate) fn child_parent_kind(node: &PenNode) -> Parent {
    match container(node).and_then(|c| c.layout.as_ref()) {
        Some(LayoutMode::None) => Parent::Stack,
        Some(LayoutMode::Vertical) => Parent::Flex { horizontal: false },
        Some(LayoutMode::Horizontal) | None => Parent::Flex { horizontal: true },
    }
}

/// `Some(horizontal)` only when the node authored `layout: "vertical"`
/// or `"horizontal"`; an absent or `none` layout is `None`. Targets that
/// leave an absent layout to absolute positioning use this to decide
/// whether a container flows its children.
pub(crate) fn explicit_flex_direction(node: &PenNode) -> Option<bool> {
    match container(node)?.layout.as_ref()? {
        LayoutMode::Vertical => Some(false),
        LayoutMode::Horizontal => Some(true),
        LayoutMode::None => None,
    }
}

/// True only when the node authored `layout: "none"` (a stack whose
/// children share one cell); an absent layout is not a stack.
pub(crate) fn is_stack(node: &PenNode) -> bool {
    matches!(
        container(node).and_then(|c| c.layout.as_ref()),
        Some(LayoutMode::None)
    )
}

/// Resolve a container's display, spacing and clipping. `None` for nodes
/// that are not containers.
pub(crate) fn container_flow(node: &PenNode) -> Option<ContainerFlow> {
    let c = container(node)?;
    let children = node.children().map(Vec::as_slice).unwrap_or_default();
    let any_absolute = children.iter().any(has_explicit_position);
    let any_flow = children.iter().any(|child| !has_explicit_position(child));
    let relative =
        any_absolute || matches!(c.layout, Some(LayoutMode::None)) && !children.is_empty();
    let display = match c.layout {
        Some(LayoutMode::None) if any_flow => ContainerDisplay::Grid,
        Some(LayoutMode::Vertical) | Some(LayoutMode::Horizontal) | None if any_flow => {
            ContainerDisplay::Flex {
                horizontal: !matches!(c.layout, Some(LayoutMode::Vertical)),
                align: align(c.align_items.as_ref()),
                justify: justify(c.justify_content.as_ref()),
                gap: gap(c.gap.as_ref()),
            }
        }
        _ => ContainerDisplay::Block,
    };
    Some(ContainerFlow {
        relative,
        display,
        padding: padding(c.padding.as_ref()),
        clip: c.clip_content == Some(true),
    })
}

fn justify(value: Option<&JustifyContent>) -> Option<Justify> {
    Some(match value? {
        JustifyContent::Start => return None,
        JustifyContent::Center => Justify::Center,
        JustifyContent::End => Justify::End,
        JustifyContent::SpaceBetween => Justify::SpaceBetween,
        JustifyContent::SpaceAround => Justify::SpaceAround,
    })
}

/// The layout engine aligns unset cross axes to the start (CSS would
/// stretch), so the default is spelled out.
fn align(value: Option<&AlignItems>) -> Align {
    match value {
        Some(AlignItems::Center) => Align::Center,
        Some(AlignItems::End) => Align::End,
        Some(AlignItems::Stretch) => Align::Stretch,
        Some(AlignItems::Start) | None => Align::Start,
    }
}

fn gap(value: Option<&NumberOrExpression>) -> Option<Length> {
    match value {
        Some(NumberOrExpression::Number(g)) if *g != 0.0 => Some(Length::Px(*g)),
        Some(NumberOrExpression::Expression(e)) => length_token(e).map(Length::Token),
        _ => None,
    }
}

/// `.op` padding follows CSS shorthand order: two values are
/// `[vertical, horizontal]`, four are `[top, right, bottom, left]`.
fn padding(value: Option<&Padding>) -> PaddingSpec {
    let (top, right, bottom, left) = match value {
        None => return PaddingSpec::None,
        Some(Padding::Uniform(p)) => (*p, *p, *p, *p),
        Some(Padding::XY([v, h])) => (*v, *h, *v, *h),
        Some(Padding::LtrB([t, r, b, l])) => (*t, *r, *b, *l),
        Some(Padding::Expression(e)) => {
            return length_token(e).map_or(PaddingSpec::None, PaddingSpec::Token);
        }
    };
    PaddingSpec::Sides {
        top,
        right,
        bottom,
        left,
    }
}

// --- Sizing -------------------------------------------------------------

/// One axis of a node's box.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum AxisSize {
    /// Content-sized: nothing is written.
    Hug,
    Px(f64),
    /// `fill_container` on the parent's main axis: take the free space.
    FillMain,
    /// `fill_container` on the parent's cross axis: stretch.
    FillCross,
    /// `fill_container` with no flow line (root, stack): the whole parent.
    FillFull,
    Token(String),
}

/// Which bound a [`Limit`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LimitKind {
    MinWidth,
    MaxWidth,
    MinHeight,
    MaxHeight,
}

/// An authored min / max size, in pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Limit {
    pub kind: LimitKind,
    pub value: f64,
}

/// A node's box sizing against its parent.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct BoxSize {
    pub width: AxisSize,
    pub height: AxisSize,
    /// Fixed on both axes inside a flex flow: must not be shrunk.
    pub shrink_fixed: bool,
    /// Fixed along the parent's main axis (the other axis may be anything):
    /// the layout engine never shrinks such an item below its size.
    pub main_axis_fixed: bool,
    pub limits: Vec<Limit>,
}

fn axis_size(value: Option<&SizingBehavior>, horizontal_axis: bool, parent: Parent) -> AxisSize {
    match value {
        Some(SizingBehavior::Number(n)) => AxisSize::Px(*n),
        Some(SizingBehavior::Keyword(SizingKeyword::FillContainer)) => match parent {
            Parent::Flex { horizontal } if horizontal == horizontal_axis => AxisSize::FillMain,
            Parent::Flex { .. } => AxisSize::FillCross,
            Parent::Root | Parent::Stack => AxisSize::FillFull,
        },
        Some(SizingBehavior::Keyword(SizingKeyword::FitContent)) => AxisSize::Hug,
        Some(SizingBehavior::Expression(expr)) => {
            length_token(expr).map_or(AxisSize::Hug, AxisSize::Token)
        }
        None => AxisSize::Hug,
    }
}

/// Text boxes: auto growth hugs its content, fixed-width wraps at the
/// authored width, fixed-width-height also pins the height.
fn text_box<'a>(
    text: &TextNode,
    width: Option<&'a SizingBehavior>,
    height: Option<&'a SizingBehavior>,
) -> (Option<&'a SizingBehavior>, Option<&'a SizingBehavior>) {
    let keyword =
        |v: Option<&'a SizingBehavior>| v.filter(|v| !matches!(v, SizingBehavior::Number(_)));
    match text.text_growth {
        Some(TextGrowth::Auto) => (keyword(width), keyword(height)),
        Some(TextGrowth::FixedWidthHeight) => (width, height),
        Some(TextGrowth::FixedWidth) | None => (width, keyword(height)),
    }
}

/// Width / height / limits of `node` inside `parent`, honouring text
/// growth modes.
pub(crate) fn box_size(node: &PenNode, parent: Parent) -> BoxSize {
    let (width, height, limits) = sizing(node);
    let main_axis_fixed = match parent {
        Parent::Flex { horizontal } => matches!(
            if horizontal { width } else { height },
            Some(SizingBehavior::Number(_))
        ),
        Parent::Root | Parent::Stack => false,
    };
    let (width, height) = match node {
        PenNode::Text(text) => text_box(text, width, height),
        _ => (width, height),
    };
    let fixed = matches!(width, Some(SizingBehavior::Number(_)))
        && matches!(height, Some(SizingBehavior::Number(_)));
    let mut out = BoxSize {
        width: axis_size(width, true, parent),
        height: axis_size(height, false, parent),
        shrink_fixed: fixed
            && matches!(parent, Parent::Flex { .. })
            && !has_explicit_position(node),
        main_axis_fixed,
        limits: Vec::new(),
    };
    if let Some(limits) = limits {
        for (kind, value) in [
            (LimitKind::MinWidth, limits.min_width),
            (LimitKind::MaxWidth, limits.max_width),
            (LimitKind::MinHeight, limits.min_height),
            (LimitKind::MaxHeight, limits.max_height),
        ] {
            if let Some(value) = value.filter(|v| v.is_finite() && *v >= 0.0) {
                out.limits.push(Limit { kind, value });
            }
        }
    }
    out
}

#[cfg(test)]
#[path = "layout_flow_tests.rs"]
mod tests;
