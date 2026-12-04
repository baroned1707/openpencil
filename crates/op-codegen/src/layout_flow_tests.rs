//! The typed auto-layout decisions, independent of any target syntax.

use super::*;

fn node(json: &str) -> PenNode {
    serde_json::from_str(json).expect("node json")
}

fn column(extra: &str, children: &str) -> PenNode {
    node(&format!(
        r#"{{"type":"frame","id":"c","layout":"vertical"{extra},"children":[{children}]}}"#
    ))
}

const FLOW_CHILD: &str = r#"{"type":"rectangle","id":"k","width":10,"height":10}"#;

#[test]
fn padding_forms_resolve_to_top_right_bottom_left() {
    let sides = |extra: &str| container_flow(&column(extra, FLOW_CHILD)).unwrap().padding;
    let all = |t, r, b, l| PaddingSpec::Sides {
        top: t,
        right: r,
        bottom: b,
        left: l,
    };
    assert_eq!(sides(r#","padding":8"#), all(8.0, 8.0, 8.0, 8.0));
    assert_eq!(sides(r#","padding":[3,9]"#), all(3.0, 9.0, 3.0, 9.0));
    assert_eq!(sides(r#","padding":[1,2,3,4]"#), all(1.0, 2.0, 3.0, 4.0));
    assert_eq!(
        sides(r#","padding":"$pad-md""#),
        PaddingSpec::Token("pad-md".into())
    );
    assert_eq!(sides(""), PaddingSpec::None);
}

#[test]
fn flex_display_carries_direction_alignment_distribution_and_gap() {
    let flow = container_flow(&column(
        r#","justifyContent":"space_between","alignItems":"stretch","gap":12"#,
        FLOW_CHILD,
    ))
    .unwrap();
    assert_eq!(
        flow.display,
        ContainerDisplay::Flex {
            horizontal: false,
            align: Align::Stretch,
            justify: Some(Justify::SpaceBetween),
            gap: Some(Length::Px(12.0)),
        }
    );
    // Unset alignment is spelled out as start; start distribution and a zero
    // gap are the defaults and stay unset.
    let flow = container_flow(&column(r#","gap":0,"justifyContent":"start""#, FLOW_CHILD)).unwrap();
    assert_eq!(
        flow.display,
        ContainerDisplay::Flex {
            horizontal: false,
            align: Align::Start,
            justify: None,
            gap: None,
        }
    );
}

#[test]
fn only_positioned_children_leave_the_flow() {
    let positioned = r#"{"type":"rectangle","id":"p","x":1,"y":2,"width":4,"height":4}"#;
    let flow = container_flow(&column("", positioned)).unwrap();
    assert_eq!(flow.display, ContainerDisplay::Block);
    assert!(flow.relative);
    let mixed = format!("{FLOW_CHILD},{positioned}");
    let flow = container_flow(&column("", &mixed)).unwrap();
    assert!(matches!(flow.display, ContainerDisplay::Flex { .. }));
    assert!(flow.relative);
}

#[test]
fn layout_none_stacks_flow_children_in_one_cell() {
    let stack = node(
        r#"{"type":"frame","id":"s","layout":"none","clipContent":true,
            "children":[{"type":"rectangle","id":"k","width":1,"height":1}]}"#,
    );
    let flow = container_flow(&stack).unwrap();
    assert_eq!(flow.display, ContainerDisplay::Grid);
    assert!(flow.relative && flow.clip);
    assert_eq!(child_parent_kind(&stack), Parent::Stack);
}

#[test]
fn an_absent_layout_is_a_flex_row_as_in_the_layout_engine() {
    let frame = node(
        r#"{"type":"frame","id":"f","children":[{"type":"rectangle","id":"k","width":1,"height":1}]}"#,
    );
    assert_eq!(child_parent_kind(&frame), Parent::Flex { horizontal: true });
    assert!(matches!(
        container_flow(&frame).unwrap().display,
        ContainerDisplay::Flex {
            horizontal: true,
            ..
        }
    ));
}

#[test]
fn fill_container_depends_on_the_parents_axis() {
    let fill =
        node(r#"{"type":"rectangle","id":"r","width":"fill_container","height":"fill_container"}"#);
    let in_row = box_size(&fill, Parent::Flex { horizontal: true });
    assert_eq!(
        (in_row.width, in_row.height),
        (AxisSize::FillMain, AxisSize::FillCross)
    );
    let in_column = box_size(&fill, Parent::Flex { horizontal: false });
    assert_eq!(
        (in_column.width, in_column.height),
        (AxisSize::FillCross, AxisSize::FillMain)
    );
    let in_stack = box_size(&fill, Parent::Stack);
    assert_eq!(
        (in_stack.width, in_stack.height),
        (AxisSize::FillFull, AxisSize::FillFull)
    );
}

#[test]
fn fixed_flow_items_do_not_shrink_and_positioned_ones_do_not_flow() {
    let fixed = node(r#"{"type":"rectangle","id":"r","width":10,"height":20}"#);
    assert!(box_size(&fixed, Parent::Flex { horizontal: true }).shrink_fixed);
    assert!(!box_size(&fixed, Parent::Stack).shrink_fixed);
    let half = node(r#"{"type":"rectangle","id":"r","width":10,"height":"fit_content"}"#);
    assert!(!box_size(&half, Parent::Flex { horizontal: true }).shrink_fixed);
    let positioned = node(r#"{"type":"rectangle","id":"r","x":0,"width":10,"height":20}"#);
    assert!(!box_size(&positioned, Parent::Flex { horizontal: true }).shrink_fixed);
}

#[test]
fn a_fixed_main_axis_is_reported_apart_from_the_both_axes_rule() {
    let item = node(r#"{"type":"rectangle","id":"r","width":"fill_container","height":70}"#);
    let in_column = box_size(&item, Parent::Flex { horizontal: false });
    assert!(in_column.main_axis_fixed && !in_column.shrink_fixed);
    let in_row = box_size(&item, Parent::Flex { horizontal: true });
    assert!(!in_row.main_axis_fixed);
    assert!(!box_size(&item, Parent::Stack).main_axis_fixed);
}

#[test]
fn limits_keep_only_finite_non_negative_bounds() {
    let node = node(
        r#"{"type":"rectangle","id":"r","width":10,"height":20,"minWidth":5,"maxHeight":-3,"maxWidth":40}"#,
    );
    let limits = box_size(&node, Parent::Root).limits;
    assert_eq!(
        limits,
        vec![
            Limit {
                kind: LimitKind::MinWidth,
                value: 5.0
            },
            Limit {
                kind: LimitKind::MaxWidth,
                value: 40.0
            },
        ]
    );
}

#[test]
fn text_growth_decides_which_numeric_sizes_survive() {
    let text = |growth: &str| {
        node(&format!(
            r#"{{"type":"text","id":"t","content":"x","textGrowth":"{growth}","width":50,"height":18}}"#
        ))
    };
    let size = |growth: &str| box_size(&text(growth), Parent::Root);
    assert_eq!(
        (size("auto").width, size("auto").height),
        (AxisSize::Hug, AxisSize::Hug)
    );
    assert_eq!(
        (size("fixed-width").width, size("fixed-width").height),
        (AxisSize::Px(50.0), AxisSize::Hug)
    );
    assert_eq!(
        (
            size("fixed-width-height").width,
            size("fixed-width-height").height
        ),
        (AxisSize::Px(50.0), AxisSize::Px(18.0))
    );
}

#[test]
fn token_lengths_resolve_only_for_plain_token_names() {
    let sized = |width: &str| {
        let rect = node(&format!(
            r#"{{"type":"rectangle","id":"r","width":"{width}","height":4}}"#
        ));
        box_size(&rect, Parent::Root).width
    };
    assert_eq!(sized("$icon-size"), AxisSize::Token("icon-size".into()));
    assert_eq!(sized("$--icon_size"), AxisSize::Token("icon_size".into()));
    assert_eq!(sized("$a.b"), AxisSize::Hug);
}
