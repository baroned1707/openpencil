//! Structure tests for the HTML motion export: where each declaration
//! lives and in which order the cascade sees it. The golden text test in
//! `tests.rs` pins exact CSS; these pin the properties that decide whether
//! the CSS works in a browser.

use crate::{Codegen, Html};

/// One rectangle with a transition and a mount animation (default
/// `fillMode`, which is `forwards`).
const HERO: &str = r#"{"version":"1.0","children":[
  {"type":"rectangle","id":"hero","width":320,"height":180,
   "transition":{"durationMs":150,"easing":"standard","properties":["opacity"]},
   "animations":[{"trigger":"mount","keyframes":[
     {"offset":0,"values":{"opacity":0,"translateY":16}},
     {"offset":1,"values":{"opacity":1,"translateY":0}}
   ],"durationMs":400,"easing":"emphasizedDecelerate"}]}
]}"#;

pub(super) fn export(json: &str) -> String {
    let doc = jian_ops_schema::load_str(json)
        .expect("test document loads")
        .value;
    Html.generate(&doc)
}

/// Text inside the single `<style>` block.
pub(super) fn style_block(html: &str) -> &str {
    let start = html.find("<style>\n").expect("style block") + "<style>\n".len();
    let end = html[start..].find("</style>").expect("style close") + start;
    &html[start..end]
}

/// Value of the `style` attribute on the element carrying
/// `data-op-motion-node="<id>"`.
pub(super) fn inline_style_of<'a>(html: &'a str, id: &str) -> &'a str {
    let marker = format!("data-op-motion-node=\"{id}\" style=\"");
    let start = html.find(&marker).expect("animated element") + marker.len();
    let end = html[start..].find('"').expect("style attribute close") + start;
    &html[start..end]
}

#[test]
fn motion_declarations_live_in_the_stylesheet_not_inline() {
    let html = export(HERO);
    let inline = inline_style_of(&html, "hero");
    assert!(!inline.contains("animation"), "inline style: {inline}");
    assert!(!inline.contains("transition"), "inline style: {inline}");
    assert!(style_block(&html).contains(concat!(
        "[data-op-motion-node=\"hero\"] {\n",
        "  transition: opacity 150ms cubic-bezier(0.2,0,0,1);\n",
        "  animation: op-hero-0 400ms cubic-bezier(0.05,0.7,0.1,1) 0ms 1 both;\n",
        "}\n"
    )));
}

#[test]
fn node_rule_comes_before_the_reduced_motion_rules() {
    let html = export(HERO);
    let css = style_block(&html);
    let node_rule = css
        .find("[data-op-motion-node=\"hero\"] {\n  transition")
        .expect("node rule");
    let media = css
        .find("@media (prefers-reduced-motion: reduce)")
        .expect("reduced-motion media block");
    assert!(
        node_rule < media,
        "the reduced-motion rule must come later to win the cascade"
    );
}

#[test]
fn ids_that_differ_only_in_punctuation_get_distinct_selectors() {
    let json = r#"{"version":"1.0","children":[
      {"type":"rectangle","id":"1:23","width":10,"height":10,
       "animations":[{"trigger":"mount","keyframes":[
         {"offset":0,"values":{"opacity":0}},{"offset":1,"values":{"opacity":1}}
       ],"durationMs":100}]},
      {"type":"rectangle","id":"1-23","width":10,"height":10,
       "animations":[{"trigger":"mount","keyframes":[
         {"offset":0,"values":{"opacity":1}},{"offset":1,"values":{"opacity":0}}
       ],"durationMs":100}]}
    ]}"#;
    let html = export(json);
    let css = style_block(&html);
    assert!(css.contains("[data-op-motion-node=\"1_3a_23\"] {"));
    assert!(css.contains("[data-op-motion-node=\"1-23\"] {"));
    assert!(css.contains("@keyframes op-1_3a_23-0 {"));
    assert!(css.contains("@keyframes op-1-23-0 {"));
    assert!(html.contains("data-op-motion-node=\"1_3a_23\""));
    assert!(html.contains("data-op-motion-node=\"1-23\""));
}

/// The reduced-motion part of the stylesheet (everything after the media
/// query opens).
fn reduced_media_block(css: &str) -> &str {
    let start = css
        .find("@media (prefers-reduced-motion: reduce)")
        .expect("reduced-motion media block");
    &css[start..]
}

#[test]
fn reduced_motion_shows_the_last_keyframe_of_a_forwards_animation() {
    let html = export(HERO);
    let reduced = reduced_media_block(style_block(&html));
    assert!(reduced.contains(concat!(
        "  [data-op-motion-node=\"hero\"] {\n",
        "    animation: none;\n",
        "    transition: none;\n",
        "    opacity: 1 !important;\n",
        "    translate: 0px 0px !important;\n",
        "  }\n"
    )));
}

#[test]
fn reduced_motion_keeps_authored_values_when_fill_mode_is_none() {
    let json = r#"{"version":"1.0","children":[
      {"type":"rectangle","id":"blink","width":10,"height":10,
       "animations":[{"trigger":"mount","keyframes":[
         {"offset":0,"values":{"opacity":0}},
         {"offset":1,"values":{"opacity":1}}
       ],"durationMs":200,"fillMode":"none"}]}
    ]}"#;
    let html = export(json);
    let reduced = reduced_media_block(style_block(&html));
    assert!(reduced.contains("animation: none;"));
    assert!(
        !reduced.contains("!important"),
        "fillMode none must not force final values: {reduced}"
    );
}

#[test]
fn reduced_motion_uses_the_keyframe_with_the_highest_offset() {
    // The loader rejects out-of-order keyframes, so the document is ascending;
    // the end state is still the keyframe with the highest offset.
    let json = r#"{"version":"1.0","children":[
      {"type":"rectangle","id":"order","width":10,"height":10,
       "animations":[{"trigger":"mount","keyframes":[
         {"offset":0,"values":{"opacity":0.1}},
         {"offset":1,"values":{"opacity":0.8}}
       ],"durationMs":200}]}
    ]}"#;
    let html = export(json);
    assert!(reduced_media_block(style_block(&html)).contains("opacity: 0.8 !important;"));
}

#[test]
fn authored_reduced_block_also_comes_after_the_node_rule() {
    let json = r#"{"version":"1.0","motion":"reduced","children":[
      {"type":"rectangle","id":"n1","width":10,"height":10,
       "animations":[{"trigger":"mount","keyframes":[
         {"offset":0,"values":{"opacity":0}},{"offset":1,"values":{"opacity":1}}
       ],"durationMs":300}]}
    ]}"#;
    let html = export(json);
    let css = style_block(&html);
    let node_rule = css
        .find("[data-op-motion-node=\"n1\"] {\n  animation:")
        .expect("node rule");
    let authored = css
        .find("/* Authored motion preference: reduced */")
        .expect("authored reduced block");
    assert!(node_rule < authored);
}

fn transition_doc(properties: &str) -> String {
    format!(
        r#"{{"version":"1.0","children":[
          {{"type":"rectangle","id":"t","width":10,"height":10,
           "transition":{{"durationMs":150,"easing":"linear","properties":{properties}}}}}
        ]}}"#
    )
}

#[test]
fn transition_uses_css_property_names_one_timing_each() {
    let html = export(&transition_doc(
        r#"["opacity","fill","stroke","cornerRadius","translateX","translateY","rotation"]"#,
    ));
    assert!(style_block(&html).contains(concat!(
        "  transition: opacity 150ms linear, background-color 150ms linear, ",
        "border-color 150ms linear, border-radius 150ms linear, translate 150ms linear, ",
        "rotate 150ms linear;\n"
    )));
}

#[test]
fn transition_without_a_property_list_covers_all() {
    let json = r#"{"version":"1.0","children":[
      {"type":"rectangle","id":"t","width":10,"height":10,"transition":{"durationMs":150}}
    ]}"#;
    let html = export(json);
    assert!(style_block(&html).contains("  transition: all 150ms "));
}

#[test]
fn transition_skips_properties_css_cannot_transition() {
    let html = export(&transition_doc(r#"["width","opacity"]"#));
    let css = style_block(&html);
    assert!(css.contains("  transition: opacity 150ms linear;\n"));
    assert!(!css.contains("width 150ms"));
}

#[test]
fn transition_with_only_unknown_properties_emits_no_rule() {
    let html = export(&transition_doc(r#"["width"]"#));
    assert!(!style_block(&html).contains("transition: width"));
    assert!(!style_block(&html).contains("[data-op-motion-node=\"t\"] {\n}"));
}

#[test]
fn fill_mode_none_exports_as_backwards_and_forwards_as_both() {
    let json = r#"{"version":"1.0","children":[
      {"type":"rectangle","id":"a","width":10,"height":10,
       "animations":[{"trigger":"mount","keyframes":[
         {"offset":0,"values":{"opacity":0}},{"offset":1,"values":{"opacity":1}}
       ],"durationMs":200,"fillMode":"none"}]},
      {"type":"rectangle","id":"b","width":10,"height":10,
       "animations":[{"trigger":"mount","keyframes":[
         {"offset":0,"values":{"opacity":0}},{"offset":1,"values":{"opacity":1}}
       ],"durationMs":200}]}
    ]}"#;
    let html = export(json);
    let css = style_block(&html);
    assert!(css.contains("animation: op-a-0 200ms cubic-bezier(0.2,0,0,1) 0ms 1 backwards;"));
    assert!(css.contains("animation: op-b-0 200ms cubic-bezier(0.2,0,0,1) 0ms 1 both;"));
}

#[test]
fn keyframes_skip_layout_properties_that_preview_ignores() {
    let json = r#"{"version":"1.0","children":[
      {"type":"rectangle","id":"m","width":10,"height":10,
       "animations":[{"trigger":"mount","keyframes":[
         {"offset":0,"values":{"opacity":0,"x":10,"y":20,"width":30,"height":40}},
         {"offset":1,"values":{"opacity":1,"x":50,"y":60,"width":70,"height":80}}
       ],"durationMs":200}]}
    ]}"#;
    let html = export(json);
    let css = style_block(&html);
    assert!(css.contains("opacity: 1;"));
    // The reduced-motion final values are built from the same keyframe
    // declarations, so this also proves they stay free of layout properties.
    assert!(css.contains("opacity: 1 !important;"));
    for layout in ["left:", "top:", "width:", "height:"] {
        assert!(
            !css.contains(layout),
            "style block must not contain {layout}"
        );
    }
}

fn element_style(html: &str) -> &str {
    // First element style attribute in the body.
    let body = &html[html.find("<body>").expect("body")..];
    let start = body.find("style=\"").expect("style attribute") + "style=\"".len();
    let end = body[start..].find('"').expect("style close") + start;
    &body[start..end]
}

#[test]
fn authored_node_opacity_is_exported() {
    let json = r#"{"version":"1.0","children":[
      {"type":"rectangle","id":"half","width":10,"height":10,"opacity":0.5}
    ]}"#;
    assert!(element_style(&export(json)).contains(";opacity:0.5"));
}

#[test]
fn zero_opacity_is_exported() {
    let json = r#"{"version":"1.0","children":[
      {"type":"rectangle","id":"gone","width":10,"height":10,"opacity":0}
    ]}"#;
    assert!(element_style(&export(json)).contains(";opacity:0"));
}

#[test]
fn full_opacity_and_expressions_are_not_exported() {
    let json = r#"{"version":"1.0","children":[
      {"type":"rectangle","id":"full","width":10,"height":10,"opacity":1},
      {"type":"rectangle","id":"fade","width":10,"height":10,"opacity":"$app.fade"}
    ]}"#;
    let html = export(json);
    let body = &html[html.find("<body>").expect("body")..];
    assert_eq!(
        body.matches("<div").count(),
        2,
        "both rectangles are exported"
    );
    assert_eq!(body.matches("opacity").count(), 0, "no opacity in the body");
}

#[test]
fn keyframes_use_individual_transform_properties() {
    let json = r#"{"version":"1.0","children":[
      {"type":"rectangle","id":"m","width":10,"height":10,"rotation":30,
       "animations":[{"trigger":"mount","keyframes":[
         {"offset":0,"values":{"translateX":0,"scaleX":1,"rotation":0}},
         {"offset":1,"values":{"translateX":50,"translateY":20,"scaleX":2,"scaleY":0.5,"rotation":90}}
       ],"durationMs":200}]}
    ]}"#;
    let html = export(json);
    let css = style_block(&html);
    assert!(css.contains("    translate: 0px 0px;\n"));
    assert!(css.contains("    translate: 50px 20px;\n"));
    assert!(css.contains("    rotate: 0deg;\n"));
    assert!(css.contains("    rotate: 90deg;\n"));
    assert!(css.contains("    scale: 1 1;\n"));
    assert!(css.contains("    scale: 2 0.5;\n"));
    assert!(
        !css.contains("transform:"),
        "no combined transform in {css}"
    );
}

#[test]
fn authored_rotation_is_a_rotate_property_so_keyframes_replace_it() {
    let json = r#"{"version":"1.0","children":[
      {"type":"rectangle","id":"r","width":10,"height":10,"rotation":30}
    ]}"#;
    let inline = element_style(&export(json)).to_string();
    assert!(inline.contains(";rotate:30deg"), "inline: {inline}");
    assert!(!inline.contains("transform"), "inline: {inline}");
}

#[test]
fn transition_maps_transform_parts_to_their_own_properties() {
    let html = export(&transition_doc(
        r#"["translateX","translateY","scaleX","rotation"]"#,
    ));
    assert!(style_block(&html).contains(
        "  transition: translate 150ms linear, scale 150ms linear, rotate 150ms linear;\n"
    ));
}

/// Writes one HTML file per case of a motion-vector file, for
/// `tools/motion_vectors.py`. Ignored in normal runs: the tool sets
/// `OP_MOTION_VECTORS` (input JSON) and `OP_MOTION_HTML_DIR` (output folder).
#[test]
#[ignore = "driven by tools/motion_vectors.py"]
fn motion_vector_export_html() {
    let (Ok(vectors_path), Ok(out_dir)) = (
        std::env::var("OP_MOTION_VECTORS"),
        std::env::var("OP_MOTION_HTML_DIR"),
    ) else {
        panic!("run this through tools/motion_vectors.py");
    };
    let text = std::fs::read_to_string(vectors_path).expect("vectors file");
    let vectors: serde_json::Value = serde_json::from_str(&text).expect("vectors json");
    for case in vectors["cases"].as_array().expect("cases array") {
        let name = case["name"].as_str().expect("case name");
        let document = jian_ops_schema::load_str(&case["document"].to_string())
            .expect("case document loads")
            .value;
        std::fs::write(
            std::path::Path::new(&out_dir).join(format!("{name}.html")),
            Html.generate(&document),
        )
        .expect("write html");
    }
}

/// A node with a mount animation (index 0) and a repeating inView animation
/// (index 1).
const IN_VIEW: &str = r#"{"version":"1.0","children":[
  {"type":"rectangle","id":"card","width":10,"height":10,
   "animations":[
     {"trigger":"mount","keyframes":[{"offset":0,"values":{"opacity":0.5}},{"offset":1,"values":{"opacity":1}}],"durationMs":100},
     {"trigger":"inView","keyframes":[{"offset":0,"values":{"opacity":0}},{"offset":1,"values":{"opacity":1}}],"durationMs":200,"once":false}
   ]}
]}"#;

#[test]
fn in_view_animation_is_paused_by_a_script_marked_rule() {
    let html = export(IN_VIEW);
    let css = style_block(&html);
    assert!(!css.contains("animation-timeline"));
    assert!(!css.contains("animation-range"));
    assert!(css.contains(concat!(
        "[data-op-motion-node=\"card\"] {\n",
        "  animation: op-card-0 100ms cubic-bezier(0.2,0,0,1) 0ms 1 both;\n",
        "}\n",
        ":where(.op-in-view-js) [data-op-motion-node=\"card\"] {\n",
        "  animation: op-card-0 100ms cubic-bezier(0.2,0,0,1) 0ms 1 both, ",
        "op-card-1 200ms cubic-bezier(0.2,0,0,1) 0ms 1 both;\n",
        "  animation-play-state: running, paused;\n",
        "}\n",
        ":where(.op-in-view-js) [data-op-motion-node=\"card\"].op-in-view {\n",
        "  animation-play-state: running;\n",
        "}\n"
    )));
    let js_rule = css.find(":where(.op-in-view-js)").expect("js rule");
    let reduced = css
        .find("@media (prefers-reduced-motion: reduce)")
        .expect("reduced");
    assert!(js_rule < reduced, "reduced-motion rules must come later");
}

#[test]
fn in_view_node_is_marked_and_the_script_is_emitted_once() {
    let html = export(IN_VIEW);
    assert!(html.contains("data-op-motion-node=\"card\" data-op-in-view=\"repeat\""));
    assert_eq!(html.matches("<script>").count(), 1);
    assert!(html.contains("new IntersectionObserver"));
    assert!(html.find("</style>").unwrap() < html.find("<script>").unwrap());
    assert!(html.find("</script>").unwrap() < html.find("</head>").unwrap());
}

#[test]
fn once_true_in_view_node_is_marked_once() {
    let json = IN_VIEW.replace(",\"once\":false", ",\"once\":true");
    assert!(export(&json).contains("data-op-in-view=\"once\""));
}

#[test]
fn documents_without_in_view_have_no_script() {
    let html = export(HERO);
    assert!(!html.contains("<script>"));
    assert!(!html.contains("data-op-in-view"));
}

/// A node with a mount animation (index 0), a repeating inView animation
/// (index 1) and a once inView animation (index 2).
const MIXED_IN_VIEW: &str = r#"{"version":"1.0","children":[
  {"type":"rectangle","id":"mixed","width":10,"height":10,
   "animations":[
     {"trigger":"mount","keyframes":[{"offset":0,"values":{"translateX":0}},{"offset":1,"values":{"translateX":10}}],"durationMs":100},
     {"trigger":"inView","keyframes":[{"offset":0,"values":{"opacity":0}},{"offset":1,"values":{"opacity":1}}],"durationMs":200,"once":false},
     {"trigger":"inView","keyframes":[{"offset":0,"values":{"scaleX":1}},{"offset":1,"values":{"scaleX":2}}],"durationMs":200,"once":true}
   ]}
]}"#;

#[test]
fn repeat_attribute_lists_only_the_animations_that_replay() {
    let html = export(MIXED_IN_VIEW);
    assert!(
        html.contains(concat!(
            "data-op-motion-node=\"mixed\" data-op-in-view=\"repeat\" ",
            "data-op-in-view-repeat=\"op-mixed-1\""
        )),
        "{html}"
    );
    // The listed name is a real animation of the node, declared in the CSS.
    let css = style_block(&html);
    assert!(css.contains("@keyframes op-mixed-1 {"));
    assert!(css.contains("op-mixed-1 200ms"));
}

#[test]
fn repeat_attribute_names_use_the_original_animation_index() {
    // Only the animation at index 2 repeats; the once one sits at index 1.
    let json = MIXED_IN_VIEW
        .replacen("\"once\":false", "\"once\":@", 1)
        .replacen("\"once\":true", "\"once\":false", 1)
        .replacen("\"once\":@", "\"once\":true", 1);
    let html = export(&json);
    assert!(
        html.contains("data-op-in-view=\"repeat\" data-op-in-view-repeat=\"op-mixed-2\""),
        "{html}"
    );
}

#[test]
fn repeat_attribute_joins_several_names_with_spaces() {
    let json = MIXED_IN_VIEW.replace("\"once\":true", "\"once\":false");
    assert!(export(&json).contains("data-op-in-view-repeat=\"op-mixed-1 op-mixed-2\""));
}

#[test]
fn all_once_node_has_no_repeat_attribute() {
    let json = MIXED_IN_VIEW.replace("\"once\":false", "\"once\":true");
    let html = export(&json);
    assert!(html.contains("data-op-in-view=\"once\""));
    // The script reads the attribute name, so look for it as an attribute.
    assert!(!html.contains("data-op-in-view-repeat=\""), "{html}");
}

#[test]
fn mount_only_node_has_no_in_view_attributes() {
    let html = export(HERO);
    assert!(html.contains("data-op-motion-node=\"hero\" style="));
    assert!(!html.contains("data-op-in-view"));
}

#[test]
fn script_resets_only_the_listed_animations() {
    let html = export(MIXED_IN_VIEW);
    assert!(html.contains("getAnimations"));
    assert!(html.contains("data-op-in-view-repeat"));
    assert!(!html.contains("style.animation"), "no node-wide restart");
}

#[test]
fn script_observes_an_untransformed_probe_not_the_animated_element() {
    let html = export(IN_VIEW);
    assert!(html.contains("data-op-in-view-probe"));
    assert!(html.contains("insertBefore"));
    assert!(html.contains("offsetLeft") && html.contains("offsetHeight"));
    assert!(html.contains("ResizeObserver"));
    assert!(html.contains("'resize'"));
    // The observer watches probes; the element itself is never observed.
    assert!(html.contains("observer.observe(pairs[q].probe)"));
    assert!(!html.contains("observer.observe(element"));
}

#[test]
fn script_starts_by_visible_height_ratio_not_by_is_intersecting_alone() {
    let html = export(IN_VIEW);
    assert!(html.contains("intersectionRect.height / entry.boundingClientRect.height >= 0.1"));
    // Deliberate deviation for nodes taller than ten windows.
    assert!(html.contains("entry.intersectionRect.height >= 0.1 * "));
    assert!(html.contains("rootBounds"));
    assert!(!html.contains("if (entry.isIntersecting) {"));
    assert!(!html.contains("{ threshold: 0.1 }"));
    // Fine threshold steps so the callback re-evaluates while scrolling.
    assert!(html.contains("thresholds.push(fine / 1000)"));
    assert!(html.contains("thresholds.push(step / 100)"));
}

#[test]
fn script_puts_the_in_view_class_on_the_element_and_unobserves_the_probe() {
    let html = export(IN_VIEW);
    assert!(html.contains("element.classList.add('op-in-view')"));
    assert!(!html.contains("probe.classList"));
    assert!(html.contains("observer.unobserve(probe)"));
}

/// Shows a keyboard-focused `inView` node at once. Its specificity (0,2,0)
/// beats the per-node rules (0,1,0), so the delay inside their `animation`
/// shorthand is overridden.
const FOCUS_RULE: &str = ":where(.op-in-view-js) [data-op-in-view].op-in-view-focus {\n  animation-delay: 0s;\n  animation-play-state: running;\n}\n";

#[test]
fn in_view_documents_carry_one_focus_reveal_rule_before_the_reduced_block() {
    let html = export(IN_VIEW);
    let css = style_block(&html);
    assert_eq!(css.matches(FOCUS_RULE).count(), 1, "css:\n{css}");
    let rule_at = css.find(FOCUS_RULE).unwrap();
    let reduced_at = css
        .find("@media (prefers-reduced-motion: reduce)")
        .expect("reduced block");
    assert!(
        rule_at < reduced_at,
        "the focus rule precedes the reduced-motion block; that block still disables \
         the animation because the focus rule never sets `animation-name`"
    );
}

#[test]
fn documents_without_in_view_animations_have_no_focus_rule() {
    let html = export(HERO); // mount animation only
    assert!(!style_block(&html).contains("op-in-view-focus"));
}

/// Text inside the exported `<script>` element.
fn script_block(html: &str) -> &str {
    let start = html.find("<script>\n").expect("script block") + "<script>\n".len();
    let end = html[start..].find("</script>").expect("script close") + start;
    &html[start..end]
}

#[test]
fn the_script_reveals_the_focused_node_and_its_animated_ancestors() {
    let html = export(IN_VIEW);
    let script = script_block(&html);
    assert!(
        script.contains("addEventListener('focusin'"),
        "listener missing"
    );
    assert!(script.contains("op-in-view-focus"));
    assert!(script.contains("node.parentNode"), "ancestor walk missing");
}
