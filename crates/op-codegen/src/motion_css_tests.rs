//! Structure tests for the HTML motion export: where each declaration lives
//! (keyframes in the stylesheet, `animation` and `transition` inline on the
//! element), how reduced motion reaches the final state, and how transitions
//! and transforms map to CSS. The golden text test in
//! `codegen_motion_css_tests.rs` pins exact CSS; these pin the properties
//! that decide whether the CSS works in a browser. In-view behaviour lives in
//! `motion_in_view_tests.rs`.

use crate::{Codegen, Html};

/// One rectangle with a transition and a mount animation (default
/// `fillMode`, which is `forwards`).
pub(super) const HERO: &str = r#"{"version":"1.0","children":[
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
    // Search the body only: the stylesheet selects the same attribute.
    let marker = format!("<div data-op-motion-node=\"{id}\"");
    let rest = &html[html.find(&marker).expect("animated element")..];
    let start = rest.find("style=\"").expect("style attribute") + "style=\"".len();
    let end = rest[start..].find('"').expect("style attribute close") + start;
    &rest[start..end]
}

/// One inline declaration (`transition:...`) of an element's style.
fn inline_declaration<'a>(html: &'a str, id: &str, property: &str) -> Option<&'a str> {
    let prefix = format!("{property}:");
    inline_style_of(html, id)
        .split(';')
        .find(|part| part.starts_with(&prefix))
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
fn keyframes_are_in_the_stylesheet_and_playback_is_inline() {
    let html = export(HERO);
    assert_eq!(
        inline_declaration(&html, "hero", "transition"),
        Some("transition:opacity 150ms cubic-bezier(0.2,0,0,1)")
    );
    assert_eq!(
        inline_declaration(&html, "hero", "animation"),
        Some("animation:op-hero-0 400ms linear 0ms 1 both")
    );
    let css = style_block(&html);
    assert!(css.contains("@keyframes op-hero-0 {"));
    assert!(
        !css.contains("animation:") && !css.contains("transition:opacity"),
        "the stylesheet must not repeat the inline playback: {css}"
    );
    // The curve lives in the keyframes, so the inline shorthand times linearly.
    assert!(css.contains("animation-timing-function: cubic-bezier(0.05,0.7,0.1,1);"));
}

#[test]
fn every_reduced_motion_declaration_is_important_because_the_animation_is_inline() {
    // An inline `style` outranks any stylesheet rule that is not `!important`.
    let html = export(HERO);
    let reduced = reduced_media_block(style_block(&html));
    let declarations: Vec<&str> = reduced
        .lines()
        .map(str::trim)
        .filter(|line| line.ends_with(';'))
        .collect();
    assert_eq!(declarations.len(), 4, "{reduced}");
    for declaration in declarations {
        assert!(declaration.ends_with("!important;"), "{declaration}");
    }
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

#[test]
fn reduced_motion_lands_a_forwards_animation_on_its_last_keyframe() {
    // Reduced motion makes every animation zero-length and undelayed, so a
    // forwards animation (exported as `both`) holds its last keyframe at once.
    let html = export(HERO);
    let reduced = reduced_media_block(style_block(&html));
    for declaration in [
        "animation-duration: 0s !important;",
        "animation-delay: 0s !important;",
        "animation-iteration-count: 1 !important;",
        "transition: none !important;",
    ] {
        assert!(reduced.contains(declaration), "{declaration} in {reduced}");
    }
    assert!(inline_style_of(&html, "hero").contains(" 1 both"));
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
    // `backwards` fills before the start only, so a zero-length run leaves
    // the authored look instead of the last keyframe.
    let animation = inline_declaration(&html, "blink", "animation").expect("animation");
    assert!(animation.ends_with(" 1 backwards"), "{animation}");
    let reduced = reduced_media_block(style_block(&html));
    assert!(
        !reduced.contains("opacity"),
        "the reduced block must not force values: {reduced}"
    );
}

#[test]
fn the_last_keyframe_carries_the_highest_offset_values() {
    // The loader rejects out-of-order keyframes, so the document is ascending;
    // the state reduced motion lands on is the keyframe with the highest offset.
    let json = r#"{"version":"1.0","children":[
      {"type":"rectangle","id":"order","width":10,"height":10,
       "animations":[{"trigger":"mount","keyframes":[
         {"offset":0,"values":{"opacity":0.1}},
         {"offset":1,"values":{"opacity":0.8}}
       ],"durationMs":200}]}
    ]}"#;
    let html = export(json);
    assert!(style_block(&html).contains("  100% {\n    opacity: 0.8;\n  }\n"));
}

#[test]
fn an_authored_reduced_preference_applies_outside_the_media_query_too() {
    let json = r#"{"version":"1.0","motion":"reduced","children":[
      {"type":"rectangle","id":"n1","width":10,"height":10,
       "animations":[{"trigger":"mount","keyframes":[
         {"offset":0,"values":{"opacity":0}},{"offset":1,"values":{"opacity":1}}
       ],"durationMs":300}]}
    ]}"#;
    let html = export(json);
    let css = style_block(&html);
    let authored = css
        .find("/* Authored motion preference: reduced */")
        .expect("authored reduced block");
    let media = css
        .find("@media (prefers-reduced-motion: reduce)")
        .expect("media block");
    assert!(authored < media);
    assert!(css[authored..media].contains("[data-op-motion-node=\"n1\"] {"));
    assert!(css[authored..media].contains("animation-duration: 0s !important;"));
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
    // A comma-separated list: a space-separated list of names is invalid CSS
    // and the browser would drop the whole declaration.
    assert_eq!(
        inline_declaration(&html, "t", "transition"),
        Some(concat!(
            "transition:opacity 150ms linear, background-color 150ms linear, ",
            "border-color 150ms linear, border-radius 150ms linear, transform 150ms linear"
        ))
    );
}

#[test]
fn transition_without_a_property_list_covers_all() {
    let json = r#"{"version":"1.0","children":[
      {"type":"rectangle","id":"t","width":10,"height":10,"transition":{"durationMs":150}}
    ]}"#;
    let html = export(json);
    let transition = inline_declaration(&html, "t", "transition").expect("transition");
    assert!(
        transition.starts_with("transition:all 150ms "),
        "{transition}"
    );
}

#[test]
fn transition_skips_properties_css_cannot_transition() {
    let html = export(&transition_doc(r#"["width","opacity"]"#));
    assert_eq!(
        inline_declaration(&html, "t", "transition"),
        Some("transition:opacity 150ms linear")
    );
}

#[test]
fn transition_with_only_unknown_properties_emits_no_declaration() {
    let html = export(&transition_doc(r#"["width"]"#));
    assert_eq!(inline_declaration(&html, "t", "transition"), None);
}

#[test]
fn transition_maps_transform_parts_to_one_transform() {
    let html = export(&transition_doc(
        r#"["translateX","translateY","scaleX","scaleY","rotation"]"#,
    ));
    assert_eq!(
        inline_declaration(&html, "t", "transition"),
        Some("transition:transform 150ms linear")
    );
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
    assert_eq!(
        inline_declaration(&html, "a", "animation"),
        Some("animation:op-a-0 200ms linear 0ms 1 backwards")
    );
    assert_eq!(
        inline_declaration(&html, "b", "animation"),
        Some("animation:op-b-0 200ms linear 0ms 1 both")
    );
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
fn keyframes_combine_the_transform_parts_in_one_transform() {
    let json = r#"{"version":"1.0","children":[
      {"type":"rectangle","id":"m","width":10,"height":10,
       "animations":[{"trigger":"mount","keyframes":[
         {"offset":0,"values":{"translateX":0,"scaleX":1,"rotation":0}},
         {"offset":1,"values":{"translateX":50,"translateY":20,"scaleX":2,"scaleY":0.5,"rotation":90}}
       ],"durationMs":200}]}
    ]}"#;
    let html = export(json);
    let css = style_block(&html);
    assert!(css.contains("    transform: translate(0px, 20px) rotate(0deg) scale(1, 0.5);\n"));
    assert!(css.contains("    transform: translate(50px, 20px) rotate(90deg) scale(2, 0.5);\n"));
    for part in ["translate:", "scale:", "rotate:"] {
        assert!(
            !css.contains(part),
            "no individual {part} property in {css}"
        );
    }
}

#[test]
fn an_authored_rotation_stays_a_transform_on_the_element() {
    let json = r#"{"version":"1.0","children":[
      {"type":"rectangle","id":"r","width":10,"height":10,"rotation":30}
    ]}"#;
    let html = export(json);
    let inline = element_style(&html);
    assert!(
        inline.contains(";transform:rotate(30deg)"),
        "inline: {inline}"
    );
}

/// A node rotated by 30 degrees with one mount animation.
fn rotated_doc(values_from: &str, values_to: &str) -> String {
    format!(
        r#"{{"version":"1.0","children":[
          {{"type":"rectangle","id":"r","width":10,"height":10,"rotation":30,
           "animations":[{{"trigger":"mount","keyframes":[
             {{"offset":0,"values":{values_from}}},{{"offset":1,"values":{values_to}}}
           ],"durationMs":200}}]}}
        ]}}"#
    )
}

#[test]
fn keyframes_without_rotation_keep_the_authored_rotation() {
    // A keyframe `transform` replaces the element's own `transform`, so a
    // slide on a rotated node has to carry the rotation along.
    let html = export(&rotated_doc(r#"{"translateX":0}"#, r#"{"translateX":50}"#));
    let css = style_block(&html);
    assert!(
        css.contains("    transform: translate(0px, 0px) rotate(30deg);\n"),
        "{css}"
    );
    assert!(
        css.contains("    transform: translate(50px, 0px) rotate(30deg);\n"),
        "{css}"
    );
}

#[test]
fn keyframes_with_rotation_replace_the_authored_rotation() {
    let html = export(&rotated_doc(r#"{"rotation":0}"#, r#"{"rotation":90}"#));
    let css = style_block(&html);
    assert!(css.contains("    transform: rotate(0deg);\n"), "{css}");
    assert!(css.contains("    transform: rotate(90deg);\n"), "{css}");
    assert!(!css.contains("rotate(30deg)"), "{css}");
}

#[test]
fn keyframes_without_a_transform_leave_the_authored_rotation_alone() {
    let html = export(&rotated_doc(r#"{"opacity":0}"#, r#"{"opacity":1}"#));
    assert!(!style_block(&html).contains("transform:"));
}

/// Writes one HTML file per case of a motion-vector file, for
/// `tools/motion_vectors.py` and `tools/check_export_in_view.py`. Ignored in
/// normal runs: the tool sets `OP_MOTION_VECTORS` (input JSON) and
/// `OP_MOTION_HTML_DIR` (output folder).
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

#[test]
fn documents_without_in_view_have_no_script() {
    let html = export(HERO);
    assert!(!html.contains("<script>"));
    assert!(!html.contains("<noscript>"));
    assert!(!html.contains("data-op-in-view"));
}

#[test]
fn mount_only_node_has_no_in_view_attributes() {
    let html = export(HERO);
    assert!(html.contains("data-op-motion-node=\"hero\" style="));
    assert!(!html.contains("data-op-in-view"));
}
