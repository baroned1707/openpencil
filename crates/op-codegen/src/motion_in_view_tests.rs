//! Structure tests for the in-view part of the HTML motion export: how an
//! `inView` animation is held, which animations the observer script may
//! replay, and the no-JavaScript fallback. `tools/check_export_in_view.py`
//! proves the behaviour in a real browser; these pin the output it relies on.

use crate::motion_css_tests::{export, inline_style_of, style_block, HERO};

/// A node with a mount animation (index 0) and a repeating inView animation
/// (index 1).
const IN_VIEW: &str = r#"{"version":"1.0","children":[
  {"type":"rectangle","id":"card","width":10,"height":10,
   "animations":[
     {"trigger":"mount","keyframes":[{"offset":0,"values":{"opacity":0.5}},{"offset":1,"values":{"opacity":1}}],"durationMs":100},
     {"trigger":"inView","keyframes":[{"offset":0,"values":{"opacity":0}},{"offset":1,"values":{"opacity":1}}],"durationMs":200,"once":false}
   ]}
]}"#;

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

/// Text inside the exported `<script>` element.
fn script_block(html: &str) -> &str {
    let start = html.find("<script>\n").expect("script block") + "<script>\n".len();
    let end = html[start..].find("</script>").expect("script close") + start;
    &html[start..end]
}

#[test]
fn only_the_in_view_animation_is_exported_paused() {
    let html = export(IN_VIEW);
    let animation = inline_style_of(&html, "card")
        .split(';')
        .find(|part| part.starts_with("animation:"))
        .expect("inline animation");
    // The mount animation (index 0) runs on load; the in-view one waits for
    // the observer instead of a scroll-driven timeline.
    assert_eq!(
        animation,
        "animation:op-card-0 100ms linear 0ms 1 both, op-card-1 200ms linear 0ms 1 both paused"
    );
    let css = style_block(&html);
    assert!(!css.contains("animation-timeline"));
    assert!(!css.contains("animation-range"));
    assert!(
        !css.contains("paused"),
        "playback is inline, not in rules: {css}"
    );
}

#[test]
fn the_stylesheet_carries_no_in_view_classes_or_rules() {
    // The observer drives the animations through the Web Animations API, so
    // the stylesheet holds only keyframes and the reduced-motion block.
    let html = export(IN_VIEW);
    let css = style_block(&html);
    assert!(!css.contains("op-in-view"), "{css}");
    assert!(!html.contains("op-in-view-js"));
    assert!(!html.contains("classList.add"));
}

#[test]
fn in_view_node_is_marked_and_the_script_is_emitted_once() {
    let html = export(IN_VIEW);
    assert!(html.contains("data-op-motion-node=\"card\" data-op-in-view=\"op-card-1\""));
    assert_eq!(html.matches("<script>").count(), 1);
    assert!(html.contains("new IntersectionObserver"));
    assert!(html.find("</style>").unwrap() < html.find("<script>").unwrap());
    assert!(html.find("</script>").unwrap() < html.find("</body>").unwrap());
}

#[test]
fn once_true_in_view_node_is_marked_once() {
    let json = IN_VIEW.replace(",\"once\":false", ",\"once\":true");
    assert!(export(&json).contains("data-op-in-view=\"op-card-1:once\""));
}

#[test]
fn the_attribute_lists_every_in_view_animation_and_marks_the_once_ones() {
    // Mount animations are not listed; the once marker stays on its own entry.
    let html = export(MIXED_IN_VIEW);
    assert!(
        html.contains("data-op-in-view=\"op-mixed-1 op-mixed-2:once\""),
        "{html}"
    );
    // Every listed name is a real animation of the node, declared in the CSS.
    let css = style_block(&html);
    for name in ["op-mixed-1", "op-mixed-2"] {
        assert!(css.contains(&format!("@keyframes {name} {{")), "{name}");
        assert!(inline_style_of(&html, "mixed").contains(&format!("{name} 200ms")));
    }
}

#[test]
fn attribute_names_use_the_original_animation_index() {
    // Only the animation at index 2 repeats; the once one sits at index 1.
    let json = MIXED_IN_VIEW
        .replacen("\"once\":false", "\"once\":@", 1)
        .replacen("\"once\":true", "\"once\":false", 1)
        .replacen("\"once\":@", "\"once\":true", 1);
    let html = export(&json);
    assert!(
        html.contains("data-op-in-view=\"op-mixed-1:once op-mixed-2\""),
        "{html}"
    );
}

#[test]
fn several_repeating_animations_are_all_listed_without_a_once_marker() {
    let json = MIXED_IN_VIEW.replace("\"once\":true", "\"once\":false");
    assert!(export(&json).contains("data-op-in-view=\"op-mixed-1 op-mixed-2\""));
}

#[test]
fn an_all_once_node_lists_every_animation_as_once() {
    let json = MIXED_IN_VIEW.replace("\"once\":false", "\"once\":true");
    assert!(export(&json).contains("data-op-in-view=\"op-mixed-1:once op-mixed-2:once\""));
}

#[test]
fn the_script_rewinds_only_repeating_animations_by_name() {
    let script = script_block(&export(MIXED_IN_VIEW)).to_owned();
    assert!(script.contains("getAnimations()"));
    // The leave branch skips `:once` animations and acts on one named
    // animation at a time, so a mount animation or a finished once animation
    // is never restarted.
    assert!(script.contains("!visible && once !== \"once\" && done.has(name)"));
    assert!(script.contains("item.animationName === name"));
    assert!(script.contains("animation.pause();\n"));
    assert!(script.contains("animation.currentTime = 0;"));
    assert!(!script.contains("style.animation"), "no node-wide restart");
}

#[test]
fn the_script_observes_an_untransformed_probe_not_the_animated_element() {
    let html = export(IN_VIEW);
    assert!(html.contains("data-op-in-view-probe"));
    assert!(html.contains("insertBefore"));
    assert!(html.contains("offsetLeft") && html.contains("offsetHeight"));
    assert!(html.contains("ResizeObserver"));
    assert!(html.contains("\"resize\""));
    // The observer watches probes; the element itself is never observed.
    assert!(html.contains("observer.observe(probe)"));
    assert!(!html.contains("observer.observe(element"));
    // Cleanup removes what the script added.
    assert!(html.contains("probe.remove()"));
    assert!(html.contains("listeners.abort()"));
}

#[test]
fn the_script_starts_by_visible_height_ratio_not_by_area() {
    // Preview counts a node as in view at 10% of its HEIGHT; the observer's
    // own ratio is by area, so the script decides from the rectangles.
    let script = script_block(&export(IN_VIEW)).to_owned();
    assert!(script.contains("entry.intersectionRect.height / height >= 0.1"));
    assert!(!script.contains("entry.intersectionRatio"));
    assert!(!script.contains("{ threshold: 0.1 }"));
    // Deliberate deviation for nodes taller than ten windows.
    assert!(script.contains("entry.intersectionRect.height >= 0.1 * windowHeight"));
    assert!(script.contains("entry.rootBounds?.height"));
    // Fine threshold steps so the callback re-evaluates while scrolling.
    assert!(script.contains("Array.from({ length: 110 }"));
}

#[test]
fn the_script_plays_animations_instead_of_toggling_classes() {
    let script = script_block(&export(IN_VIEW)).to_owned();
    assert!(script.contains("animation.play();"));
    assert!(script.contains("instanceof CSSAnimation"));
    assert!(!script.contains("classList"));
}

#[test]
fn the_script_reveals_the_focused_node_and_its_animated_ancestors() {
    let script = script_block(&export(IN_VIEW)).to_owned();
    assert!(
        script.contains("document.addEventListener(\"focusin\""),
        "listener missing"
    );
    assert!(
        script.contains("node.parentElement"),
        "ancestor walk missing"
    );
    // The authored delay is dropped for the reveal and restored on rewind.
    assert!(script.contains("updateTiming({ delay: 0 })"));
    assert!(script.contains("authoredDelay"));
}

#[test]
fn a_focused_node_is_never_rewound() {
    let script = script_block(&export(IN_VIEW)).to_owned();
    let guard = script
        .find("element.contains(document.activeElement)) continue;")
        .expect("focus guard");
    let rewind = script.find("animation.pause();").expect("rewind");
    assert!(guard < rewind);
}

#[test]
fn in_view_documents_have_a_no_javascript_fallback_that_runs_the_animations() {
    // Without the script an in-view animation would stay paused on its first
    // keyframe, hiding the node for good. The `<noscript>` rule is
    // `!important` because the `paused` it overrides is inline.
    let html = export(IN_VIEW);
    let head = &html[..html.find("</head>").expect("head close")];
    assert!(head.contains(concat!(
        "<noscript><style>\n",
        "[data-op-in-view] {\n",
        "  animation-play-state: running !important;\n",
        "}\n",
        "</style></noscript>\n"
    )));
    assert_eq!(html.matches("<noscript>").count(), 1);
    // The main stylesheet stays the first `<style>` block.
    assert!(!style_block(&html).contains("op-in-view"));
}

#[test]
fn mount_only_documents_have_no_no_javascript_fallback() {
    assert!(!export(HERO).contains("<noscript>"));
}

#[test]
fn reduced_motion_still_covers_in_view_animations() {
    // The reduced-motion block zeroes duration and delay for every animated
    // node, in-view ones included: an animation paused on its first keyframe
    // then has no length, so it already shows its final (or authored) state.
    let html = export(IN_VIEW);
    let css = style_block(&html);
    let reduced = &css[css.find("@media (prefers-reduced-motion: reduce)").unwrap()..];
    assert!(reduced.contains("[data-op-motion-node=\"card\"] {"));
    assert!(reduced.contains("animation-duration: 0s !important;"));
    assert!(reduced.contains("animation-delay: 0s !important;"));
}
