//! The React target's auto-layout flow: it writes the same declarations as
//! the HTML target, spelled as JSX style objects.

use super::*;

fn doc(json: &str) -> PenDocument {
    jian_ops_schema::load_str(json).expect("document").value
}

/// Text of every JSX `style={{...}}` object, in document order.
fn jsx_styles(jsx: &str) -> Vec<&str> {
    let mut styles = Vec::new();
    let mut rest = jsx;
    while let Some(at) = rest.find("style={{") {
        rest = &rest[at + "style={{".len()..];
        let end = rest.find("}}").expect("style end");
        styles.push(&rest[..end]);
    }
    styles
}

/// Text of every HTML `style="..."` attribute, in document order.
fn html_styles(html: &str) -> Vec<&str> {
    let mut styles = Vec::new();
    let mut rest = html;
    while let Some(at) = rest.find("style=\"") {
        rest = &rest[at + "style=\"".len()..];
        let end = rest.find('"').expect("style end");
        styles.push(&rest[..end]);
    }
    styles
}

/// Properties React writes without a unit when given a number.
const UNITLESS: [&str; 3] = ["flex", "flexShrink", "opacity"];

/// `flexShrink: 0, left: 12, padding: '4px 12px'` as the CSS declarations
/// the browser ends up with: `flex-shrink:0`, `left:12px`, `padding:4px 12px`.
fn css_of_style_object(style: &str) -> Vec<String> {
    // Values never contain a comma: the entries split cleanly.
    style
        .split(", ")
        .map(|entry| {
            let (key, value) = entry.split_once(": ").expect("key: value");
            let name = key.chars().fold(String::new(), |mut out, c| {
                if c.is_ascii_uppercase() {
                    out.push('-');
                }
                out.push(c.to_ascii_lowercase());
                out
            });
            let value = match value.strip_prefix('\'') {
                Some(quoted) => quoted
                    .strip_suffix('\'')
                    .expect("closing quote")
                    .to_string(),
                None if UNITLESS.contains(&key) || value == "0" => value.to_string(),
                None => format!("{value}px"),
            };
            format!("{name}:{value}")
        })
        .collect()
}

/// The declarations of an HTML style attribute; React writes a zero as
/// `0`, so `0px` is spelled the same way to compare them.
fn declarations(css: &str) -> Vec<String> {
    css.split(';')
        .map(|declaration| match declaration.strip_suffix(":0px") {
            Some(name) => format!("{name}:0"),
            None => declaration.to_string(),
        })
        .collect()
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
fn an_explicit_flex_container_and_its_flow_children_are_written_as_flex_style_objects() {
    let jsx = React.generate(&doc(COLUMN));
    assert_eq!(
        jsx_styles(&jsx),
        [
            "position: 'absolute', left: 10, top: 20, width: 300, height: 200, \
             boxSizing: 'border-box', display: 'flex', flexDirection: 'column', \
             alignItems: 'center', justifyContent: 'space-between', gap: 8, \
             padding: '4px 12px', overflow: 'hidden'",
            "width: 50, height: 30, flexShrink: 0, boxSizing: 'border-box', \
             background: 'rgb(255,0,0)'",
            "alignSelf: 'stretch', flex: '1 1 auto', minHeight: 0, boxSizing: 'border-box'",
            "position: 'absolute', left: 5, top: 6, width: 20, height: 20",
        ]
    );
}

#[test]
fn react_style_objects_are_the_html_declarations_for_the_same_nodes() {
    let json = r##"{"version":"1.0","children":[
      {"type":"frame","id":"page","x":10,"y":20,"width":300,"height":200,"layout":"vertical",
       "gap":8,"padding":[4,12,6,2],"justifyContent":"center","alignItems":"end",
       "children":[
         {"type":"frame","id":"row","width":"fill_container","height":50,"layout":"horizontal",
          "gap":4,"justifyContent":"space_around","clipContent":true,"cornerRadius":6,
          "fill":[{"type":"solid","color":"#00ff00"}],"children":[
            {"type":"rectangle","id":"a","width":"fill_container","height":20},
            {"type":"ellipse","id":"b","width":30,"height":"fill_container"},
            {"type":"text","id":"t","content":"hi","width":20,"height":10}]},
         {"type":"rectangle","id":"fixed","width":50,"height":30,"fill":[{"type":"solid","color":"#ff0000"}]},
         {"type":"frame","id":"stack","width":60,"height":60,"layout":"none","children":[
           {"type":"rectangle","id":"badge","x":3,"y":4,"width":5,"height":5}]},
         {"type":"frame","id":"hug","width":"fit_content","height":"fit_content","layout":"horizontal","padding":6,
          "children":[{"type":"rectangle","id":"hug-child","width":10,"height":10}]},
         {"type":"rectangle","id":"hidden","width":9,"height":9,"visible":false},
         {"type":"rectangle","id":"pin","x":5,"y":6,"width":20,"height":20}
       ]},
      {"type":"rectangle","id":"plain","x":400,"y":0,"width":10,"height":10}
    ]}"##;
    let document = doc(json);
    let html = Html.generate(&document);
    let jsx = React.generate(&document);
    let react: Vec<Vec<String>> = jsx_styles(&jsx)
        .into_iter()
        .map(css_of_style_object)
        .collect();
    let html: Vec<Vec<String>> = html_styles(&html).into_iter().map(declarations).collect();
    assert_eq!(html.len(), 12);
    assert_eq!(react, html);
}

#[test]
fn documents_without_an_explicit_flex_layout_keep_the_absolute_style_objects() {
    let jsx = React.generate(&doc(r##"{"version":"1.0","children":[
      {"type":"frame","id":"a","x":1,"y":2,"width":100,"height":80,"padding":9,"gap":4,
       "clipContent":true,"fill":[{"type":"solid","color":"#0000ff"}],"children":[
        {"type":"rectangle","id":"b","width":10,"height":10},
        {"type":"frame","id":"c","x":3,"y":4,"width":"fill_container","height":20,"layout":"none","children":[
          {"type":"text","id":"t","content":"hi","width":5,"height":6}]}]}]}"##));
    assert_eq!(
        jsx_styles(&jsx),
        [
            "position: 'absolute', left: 1, top: 2, width: 100, height: 80, background: 'rgb(0,0,255)'",
            "position: 'absolute', left: 0, top: 0, width: 10, height: 10",
            "position: 'absolute', left: 3, top: 4, width: 0, height: 20",
            "position: 'absolute', left: 0, top: 0, width: 5, height: 6",
        ]
    );
}

#[test]
fn a_horizontal_container_inside_an_absolute_frame_flows_its_children_only() {
    let jsx = React.generate(&doc(r##"{"version":"1.0","children":[
      {"type":"frame","id":"stack","x":0,"y":0,"width":200,"height":100,"layout":"none","children":[
        {"type":"frame","id":"row","x":10,"y":10,"width":150,"height":40,"layout":"horizontal","gap":5,"children":[
          {"type":"rectangle","id":"a","width":20,"height":20},
          {"type":"rectangle","id":"b","width":"fill_container","height":20}]}]}]}"##));
    let styles = jsx_styles(&jsx);
    assert_eq!(
        styles[0],
        "position: 'absolute', left: 0, top: 0, width: 200, height: 100"
    );
    assert_eq!(
        styles[1],
        "position: 'absolute', left: 10, top: 10, width: 150, height: 40, boxSizing: 'border-box', \
         display: 'flex', alignItems: 'flex-start', gap: 5"
    );
    assert_eq!(
        styles[2],
        "width: 20, height: 20, flexShrink: 0, boxSizing: 'border-box'"
    );
    assert_eq!(
        styles[3],
        "flex: '1 1 0%', minWidth: 0, height: 20, boxSizing: 'border-box'"
    );
}

#[test]
fn a_flowing_container_with_children_is_the_containing_block_of_its_positioned_children() {
    let jsx = React.generate(&doc(r##"{"version":"1.0","children":[
      {"type":"frame","id":"row","width":100,"height":50,"layout":"horizontal","children":[
        {"type":"frame","id":"card","width":40,"height":40,"layout":"none","children":[
          {"type":"rectangle","id":"badge","x":3,"y":4,"width":5,"height":5}]}]}]}"##));
    assert_eq!(
        jsx_styles(&jsx)[1],
        "position: 'relative', width: 40, height: 40, flexShrink: 0, boxSizing: 'border-box'"
    );
}

#[test]
fn hidden_children_are_not_emitted_inside_a_flex_container() {
    let jsx = React.generate(&doc(r##"{"version":"1.0","children":[
      {"type":"frame","id":"f","x":0,"y":0,"width":9,"height":9,"layout":"vertical","children":[
        {"type":"rectangle","id":"a","width":1,"height":1,"visible":false},
        {"type":"rectangle","id":"b","width":2,"height":2}]}]}"##));
    assert_eq!(jsx_styles(&jsx).len(), 2);
    assert!(!jsx.contains("width: 1,"), "{jsx}");
}

#[test]
fn fill_container_inside_a_layout_none_frame_is_the_size_of_the_frame() {
    let jsx = React.generate(&doc(r##"{"version":"1.0","children":[
      {"type":"frame","id":"stack","x":40,"y":30,"width":300,"height":200,"layout":"none","children":[
        {"type":"rectangle","id":"bg","width":"fill_container","height":"fill_container"},
        {"type":"rectangle","id":"pin","x":5,"y":5,"width":20,"height":20}]}]}"##));
    assert_eq!(
        jsx_styles(&jsx),
        [
            "position: 'absolute', left: 40, top: 30, width: 300, height: 200",
            "position: 'absolute', left: 0, top: 0, width: '100%', height: '100%', \
             boxSizing: 'border-box'",
            "position: 'absolute', left: 5, top: 5, width: 20, height: 20",
        ]
    );
}

#[test]
fn a_flow_child_of_a_padded_stack_is_spelled_like_html() {
    let jsx = React.generate(&doc(r##"{"version":"1.0","children":[
      {"type":"frame","id":"stack","width":300,"height":200,"layout":"none","padding":16,"children":[
        {"type":"rectangle","id":"bg","width":"fill_container","height":"fill_container"}]}]}"##));
    assert_eq!(
        jsx_styles(&jsx)[1],
        "position: 'absolute', left: 16, top: 16, width: 'calc(100% - 32px)', \
         height: 'calc(100% - 32px)', boxSizing: 'border-box'"
    );
}

#[test]
fn a_stroke_on_a_flex_container_is_an_inset_shadow_in_the_style_object() {
    let jsx = React.generate(&doc(r##"{"version":"1.0","children":[
      {"type":"frame","id":"box","x":0,"y":300,"width":300,"height":200,"layout":"vertical",
       "stroke":{"thickness":1,"fill":[{"type":"solid","color":"#ff0000"}]},"children":[
        {"type":"rectangle","id":"fill","width":"fill_container","height":"fill_container"}]}]}"##));
    let style = jsx_styles(&jsx)[0];
    assert!(
        style.ends_with(", boxShadow: 'inset 0 0 0 1px rgb(255,0,0)'"),
        "{style}"
    );
    assert!(!style.contains("border:"), "{style}");
}

#[test]
fn a_style_object_never_repeats_a_key() {
    // fill_container on the main axis writes `min-width:0`; an authored
    // minWidth writes `min-width:120px` after it. CSS lets the later one win;
    // a JS object literal with two `minWidth` keys is a TS1117 error.
    let document = doc(r##"{"version":"1.0","children":[
      {"type":"frame","id":"row","x":0,"y":0,"width":400,"height":50,"layout":"horizontal","children":[
        {"type":"rectangle","id":"grow","width":"fill_container","height":20,"minWidth":120}]}]}"##);
    let html = Html.generate(&document);
    // HTML keeps both declarations (the browser applies the later one).
    assert!(
        html.contains("flex:1 1 0%;min-width:0;height:20px;"),
        "{html}"
    );
    assert!(html.contains(";min-width:120px"), "{html}");
    let jsx = React.generate(&document);
    for style in jsx_styles(&jsx) {
        let mut keys: Vec<&str> = style
            .split(", ")
            .map(|entry| entry.split_once(": ").expect("key: value").0)
            .collect();
        let total = keys.len();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), total, "duplicate key in {style}");
    }
    let grow = jsx_styles(&jsx)[1];
    assert!(grow.contains("minWidth: 120"), "{grow}");
    assert!(!grow.contains("minWidth: 0"), "{grow}");
}
