//! The HTML target's auto-layout flow: explicit `vertical` / `horizontal`
//! containers become CSS flex, everything else keeps the absolute output.

use super::*;

fn doc(json: &str) -> PenDocument {
    jian_ops_schema::load_str(json).expect("document").value
}

/// The body markup between `<body>` and `</body>`.
fn body(html: &str) -> &str {
    let start = html.find("<body>\n").expect("body") + "<body>\n".len();
    &html[start..html.find("</body>").expect("body end")]
}

/// The inline style of the element whose `<tag` line starts at `nth`
/// occurrence of the style prefix; tests locate elements by distinctive text.
fn style_of<'a>(html: &'a str, marker: &str) -> &'a str {
    let at = html
        .find(marker)
        .unwrap_or_else(|| panic!("no {marker} in {html}"));
    let rest = &html[at..];
    let start = rest.find("style=\"").expect("style") + "style=\"".len();
    &rest[start..start + rest[start..].find('"').expect("style end")]
}

const COLUMN: &str = r##"{"version":"1.0","children":[
  {"type":"frame","id":"page","x":10,"y":20,"width":300,"height":200,"layout":"vertical",
   "gap":8,"padding":[4,12],"justifyContent":"space_between","alignItems":"center",
   "clipContent":true,
   "children":[
     {"type":"rectangle","id":"fixed","width":50,"height":30,"fill":[{"type":"solid","color":"#ff0000"}]},
     {"type":"rectangle","id":"grow","width":"fill_container","height":"fill_container"},
     {"type":"rectangle","id":"pin","x":5,"y":6,"width":20,"height":20}
   ]}
]}"##;

#[test]
fn explicit_flex_container_and_flow_children_are_written_as_css_flex() {
    let html = Html.generate(&doc(COLUMN));
    assert_eq!(
        style_of(&html, "<div"),
        "position:absolute;left:10px;top:20px;width:300px;height:200px;box-sizing:border-box;\
         display:flex;flex-direction:column;align-items:center;justify-content:space-between;\
         gap:8px;padding:4px 12px;overflow:hidden"
    );
    // A fixed flow child has no position and does not shrink.
    assert_eq!(
        style_of(&html, "<div style=\"width:50px"),
        "width:50px;height:30px;flex-shrink:0;box-sizing:border-box;background:rgb(255,0,0)"
    );
    // fill_container: main axis (height in a column) grows, cross axis stretches.
    assert_eq!(
        style_of(&html, "<div style=\"align-self"),
        "align-self:stretch;flex:1 1 auto;min-height:0;box-sizing:border-box"
    );
}

#[test]
fn fill_container_width_shares_the_free_width_and_a_fixed_main_axis_never_shrinks() {
    let html = Html.generate(&doc(
        r#"{"version":"1.0","children":[
          {"type":"frame","id":"row","x":0,"y":0,"width":200,"height":50,"layout":"horizontal","children":[
            {"type":"rectangle","id":"fill","width":"fill_container","height":20},
            {"type":"rectangle","id":"main-fixed","width":30,"height":"fill_container"}]}]}"#,
    ));
    assert_eq!(
        style_of(&html, "<div style=\"flex:1"),
        "flex:1 1 0%;min-width:0;height:20px;box-sizing:border-box"
    );
    assert_eq!(
        style_of(&html, "<div style=\"width:30px"),
        "width:30px;align-self:stretch;flex-shrink:0;box-sizing:border-box"
    );
}

#[test]
fn a_positioned_child_keeps_its_left_top_and_size_inside_a_flex_container() {
    let html = Html.generate(&doc(COLUMN));
    assert_eq!(
        style_of(&html, "<div style=\"position:absolute;left:5px"),
        "position:absolute;left:5px;top:6px;width:20px;height:20px"
    );
}

#[test]
fn a_flowing_container_with_children_is_the_containing_block_of_its_positioned_children() {
    let html = Html.generate(&doc(r#"{"version":"1.0","children":[
          {"type":"frame","id":"row","width":100,"height":50,"layout":"horizontal","children":[
            {"type":"frame","id":"card","width":40,"height":40,"layout":"none","children":[
              {"type":"rectangle","id":"badge","x":3,"y":4,"width":5,"height":5}]}]}]}"#));
    assert_eq!(
        style_of(&html, "<div style=\"position:relative"),
        "position:relative;width:40px;height:40px;flex-shrink:0;box-sizing:border-box"
    );
    assert!(html.contains("left:3px;top:4px;width:5px;height:5px"));
}

#[test]
fn hug_axes_are_left_out_instead_of_written_as_zero_pixels() {
    let html = Html.generate(&doc(r#"{"version":"1.0","children":[
          {"type":"frame","id":"hug","x":0,"y":0,"width":"fit_content","height":"fit_content",
           "layout":"horizontal","padding":6,"children":[
            {"type":"rectangle","id":"a","width":10,"height":10}]}]}"#));
    let style = style_of(&html, "<div");
    assert!(
        !style.contains("width:0px") && !style.contains("height:0px"),
        "{style}"
    );
    assert!(style.contains("padding:6px"), "{style}");
}

#[test]
fn documents_without_an_explicit_flex_layout_keep_the_absolute_output() {
    // No `layout`, and `layout: none`: byte-identical to what Vue (which
    // keeps the absolute emission) puts in its template.
    let json = r#"{"version":"1.0","children":[
      {"type":"frame","id":"a","x":1,"y":2,"width":100,"height":80,"padding":9,
       "gap":4,"clipContent":true,"children":[
        {"type":"rectangle","id":"b","width":10,"height":10},
        {"type":"frame","id":"c","x":3,"y":4,"width":"fill_container","height":20,"layout":"none","children":[
          {"type":"text","id":"t","content":"hi","width":5,"height":6}]}]}]}"#;
    let document = doc(json);
    let html = Html.generate(&document);
    let vue = Vue.generate(&document);
    let template = &vue[vue.find("<template>\n").unwrap() + 11..vue.find("</template>").unwrap()];
    assert_eq!(body(&html), template);
    assert!(!html.contains("display:flex") && !html.contains("box-sizing"));
}

#[test]
fn vue_and_svelte_keep_the_absolute_emission_for_flex_layouts() {
    let document = doc(COLUMN);
    for output in [Vue.generate(&document), Svelte.generate(&document)] {
        assert!(!output.contains("display:flex"), "{output}");
        assert!(!output.contains("box-sizing"), "{output}");
    }
}

/// Every `left:..px;top:..px` pair written, in document order.
fn positions(html: &str) -> Vec<&str> {
    html.split("left:")
        .skip(1)
        .map(|rest| {
            let end = rest
                .find(";width")
                .or_else(|| rest.find(';'))
                .unwrap_or(rest.len());
            let after_top = rest[..end].len();
            &rest[..after_top]
        })
        .collect()
}

#[test]
fn every_positioned_node_keeps_its_left_and_top() {
    let document = doc(COLUMN);
    // The flex container and the pinned child keep theirs; the two flow
    // children had no x / y, so there is nothing to keep (the absolute
    // output put them both at 0,0).
    assert_eq!(
        positions(&Html.generate(&document)),
        ["10px;top:20px", "5px;top:6px"]
    );
    assert_eq!(
        positions(&Vue.generate(&document)),
        ["10px;top:20px", "0px;top:0px", "0px;top:0px", "5px;top:6px"]
    );
}

#[test]
fn padding_uses_the_shortest_css_shorthand() {
    let padded = |padding: &str| {
        let html = Html.generate(&doc(&format!(
            r#"{{"version":"1.0","children":[{{"type":"frame","id":"f","x":0,"y":0,"width":9,"height":9,
               "layout":"horizontal","padding":{padding},"children":[
               {{"type":"rectangle","id":"a","width":1,"height":1}}]}}]}}"#
        )));
        style_of(&html, "<div").to_string()
    };
    assert!(padded("7").contains(";padding:7px"));
    assert!(padded("[1,2]").contains(";padding:1px 2px"));
    assert!(padded("[1,2,3,4]").contains(";padding:1px 2px 3px 4px"));
    assert!(!padded("0").contains("padding"));
    assert!(!padded("\"$space-md\"").contains("padding"));
}

#[test]
fn hidden_children_are_not_emitted_inside_a_flex_container() {
    let html = Html.generate(&doc(r#"{"version":"1.0","children":[
          {"type":"frame","id":"f","x":0,"y":0,"width":9,"height":9,"layout":"vertical","children":[
            {"type":"rectangle","id":"a","width":1,"height":1,"visible":false},
            {"type":"rectangle","id":"b","width":2,"height":2}]}]}"#));
    assert!(!html.contains("width:1px"), "{html}");
    assert!(html.contains("width:2px"));
}

const STACK_FILL: &str = r##"{"version":"1.0","children":[
  {"type":"frame","id":"stack","x":40,"y":30,"width":300,"height":200,"layout":"none","children":[
    {"type":"rectangle","id":"bg","width":"fill_container","height":"fill_container"},
    {"type":"rectangle","id":"bar","x":5,"y":6,"width":"fill_container","height":20},
    {"type":"rectangle","id":"pin","x":5,"y":5,"width":20,"height":20}]}]}"##;

#[test]
fn fill_container_inside_a_layout_none_frame_is_the_size_of_the_frame() {
    let html = Html.generate(&doc(STACK_FILL));
    // Not `0px`: the layout engine resolves the axis to the whole frame.
    assert_eq!(
        style_of(
            &html,
            "<div style=\"position:absolute;left:0px;top:0px;width:100%"
        ),
        "position:absolute;left:0px;top:0px;width:100%;height:100%;box-sizing:border-box"
    );
    // Only the filling axis changes; a positioned child keeps its x / y.
    assert_eq!(
        style_of(
            &html,
            "<div style=\"position:absolute;left:5px;top:6px;width:100%"
        ),
        "position:absolute;left:5px;top:6px;width:100%;height:20px;box-sizing:border-box"
    );
    // A fixed-size layer of the same frame keeps the legacy declarations.
    assert_eq!(
        style_of(&html, "<div style=\"position:absolute;left:5px;top:5px"),
        "position:absolute;left:5px;top:5px;width:20px;height:20px"
    );
    // The frame itself is the containing block of its percentages.
    assert!(html.contains("position:absolute;left:40px;top:30px;width:300px;height:200px"));
}

#[test]
fn fill_container_outside_a_layout_none_frame_keeps_the_legacy_output() {
    // An absent `layout` and a root are not stacks: still written as 0px,
    // and Vue / Svelte keep the legacy output everywhere.
    let json = r#"{"version":"1.0","children":[
      {"type":"rectangle","id":"root-fill","x":0,"y":0,"width":"fill_container","height":10},
      {"type":"frame","id":"plain","x":1,"y":2,"width":50,"height":50,"children":[
        {"type":"rectangle","id":"inner","width":"fill_container","height":"fill_container"}]}]}"#;
    let html = Html.generate(&doc(json));
    assert!(!html.contains("100%"), "{html}");
    assert_eq!(html.matches("width:0px;height:10px").count(), 1);
    assert!(html.contains("left:0px;top:0px;width:0px;height:0px"));
    let vue = Vue.generate(&doc(STACK_FILL));
    assert!(!vue.contains("100%"), "{vue}");
}

const PADDED_STACK: &str = r##"{"version":"1.0","children":[
  {"type":"frame","id":"stack","x":40,"y":30,"width":300,"height":200,"layout":"none","padding":16,"children":[
    {"type":"rectangle","id":"bg","width":"fill_container","height":"fill_container"},
    {"type":"rectangle","id":"flow","width":20,"height":10},
    {"type":"rectangle","id":"bar","x":5,"y":6,"width":"fill_container","height":20},
    {"type":"rectangle","id":"pin","x":5,"y":5,"width":20,"height":20}]}]}"##;

#[test]
fn a_flow_child_of_a_padded_stack_starts_inside_the_padding() {
    let html = Html.generate(&doc(PADDED_STACK));
    // The layout engine puts a child without x / y in the content box:
    // 300 x 200 with padding 16 -> (16, 16, 268, 168).
    assert_eq!(
        style_of(
            &html,
            "<div style=\"position:absolute;left:16px;top:16px;width:calc"
        ),
        "position:absolute;left:16px;top:16px;width:calc(100% - 32px);\
         height:calc(100% - 32px);box-sizing:border-box"
    );
    // A fixed-size flow child is offset by the padding too.
    assert_eq!(
        style_of(
            &html,
            "<div style=\"position:absolute;left:16px;top:16px;width:20px"
        ),
        "position:absolute;left:16px;top:16px;width:20px;height:10px"
    );
    // A positioned child is measured from the frame's padding box: it keeps
    // its x / y and a filling axis is the whole frame, as before.
    assert_eq!(
        style_of(
            &html,
            "<div style=\"position:absolute;left:5px;top:6px;width:100%"
        ),
        "position:absolute;left:5px;top:6px;width:100%;height:20px;box-sizing:border-box"
    );
    assert_eq!(
        style_of(&html, "<div style=\"position:absolute;left:5px;top:5px"),
        "position:absolute;left:5px;top:5px;width:20px;height:20px"
    );
}

#[test]
fn asymmetric_stack_padding_offsets_each_side() {
    let html = Html.generate(&doc(
        r#"{"version":"1.0","children":[
          {"type":"frame","id":"stack","width":300,"height":200,"layout":"none","padding":[10,20,30,40],"children":[
            {"type":"rectangle","id":"bg","width":"fill_container","height":"fill_container"}]}]}"#,
    ));
    assert!(
        html.contains(
            "left:40px;top:10px;width:calc(100% - 60px);height:calc(100% - 40px);box-sizing:border-box"
        ),
        "{html}"
    );
}

#[test]
fn a_stack_without_padding_keeps_its_flow_children_output() {
    let html = Html.generate(&doc(STACK_FILL));
    assert!(!html.contains("calc("), "{html}");
}

fn stroked_column(layout: &str) -> String {
    format!(
        r##"{{"version":"1.0","children":[
  {{"type":"frame","id":"box","x":0,"y":0,"width":300,"height":200,{layout}"padding":16,
   "stroke":{{"thickness":1,"fill":[{{"type":"solid","color":"#ff0000"}}]}},"children":[
    {{"type":"rectangle","id":"fill","width":"fill_container","height":"fill_container"}}]}}]}}"##
    )
}

#[test]
fn a_stroke_on_a_flex_container_does_not_take_layout_space() {
    let html = Html.generate(&doc(&stroked_column(r#""layout":"vertical","#)));
    let style = style_of(&html, "<div");
    // A CSS border would shrink the content box by 2px; an inset shadow draws
    // the same line inside the box, as the layout engine (no border) sees it.
    assert!(!style.contains("border:"), "{style}");
    assert!(
        style.ends_with(";box-shadow:inset 0 0 0 1px rgb(255,0,0)"),
        "{style}"
    );
}

#[test]
fn a_stroke_outside_the_flex_path_is_still_a_border() {
    // A root absolute frame (no explicit flex layout) keeps the legacy output.
    let html = Html.generate(&doc(&stroked_column("")));
    assert!(html.contains(";border:1px solid rgb(255,0,0)"), "{html}");
    assert!(!html.contains("box-shadow"), "{html}");
}

#[test]
fn a_stroked_flow_leaf_keeps_its_border() {
    // A node without children has no content box to shrink and an image would
    // hide an inset shadow: only containers get the shadow.
    let html = Html.generate(&doc(
        r##"{"version":"1.0","children":[
          {"type":"frame","id":"col","x":0,"y":0,"width":100,"height":100,"layout":"vertical","children":[
            {"type":"rectangle","id":"leaf","width":20,"height":20,
             "stroke":{"thickness":2,"fill":[{"type":"solid","color":"#00ff00"}]}}]}]}"##,
    ));
    assert!(html.contains("border:2px solid rgb(0,255,0)"), "{html}");
    assert!(!html.contains("box-shadow"), "{html}");
}
