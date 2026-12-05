//! The script that starts in-view motion in the HTML, Vue and Svelte exports.
//!
//! Preview starts an in-view animation when at least 10% of its node's
//! HEIGHT is inside the visible window (and it overlaps horizontally): once
//! when the declaration says `once`, otherwise again on every re-entry. CSS scroll timelines scrub with the
//! scroll position instead, so the export keeps in-view animations paused
//! on their first keyframe and lets an IntersectionObserver start them.
//! The observer lives in one function, written so it is valid both as
//! plain JavaScript and as strict TypeScript, so component targets can call
//! it from their own lifecycle hooks. For that reason it carries no type
//! annotations, and it stays free of implicitly-`any` parameters and
//! evolving arrays, which strict TypeScript rejects.

use super::codegen_motion_css::{
    has_in_view_motion, has_in_view_motion_for_roots, has_manual_motion,
};
use jian_ops_schema::node::PenNode;
use jian_ops_schema::PenDocument;

/// The HTML page's observer `<script>`, or an empty string when nothing
/// animates in view.
pub(super) fn render(roots: &[&PenNode], include_hidden: bool) -> String {
    let mut out = String::new();
    if has_manual_motion(roots, include_hidden) {
        out.push_str(MANUAL_MOTION);
    }
    if !has_in_view_motion_for_roots(roots.iter().copied(), include_hidden) {
        return out;
    }
    let observer: String = OBSERVE_IN_VIEW_MOTION
        .lines()
        .map(|line| match line {
            "" => "\n".to_owned(),
            line => format!("  {line}\n"),
        })
        .collect();
    out.push_str(&format!(
        "<script>\n(() => {{\n{observer}  observeInViewMotion();\n}})();\n</script>\n"
    ));
    out
}

/// The HTML page's `<noscript>` rule, or an empty string when nothing
/// animates in view. An in-view animation is exported paused on its first
/// keyframe and only the observer script starts it, so without JavaScript a
/// node that fades or slides in would stay hidden for good. This rule lets
/// those animations run on load instead (the inline `paused` is not
/// `!important`, so the stylesheet wins).
pub(super) fn no_script_fallback(roots: &[&PenNode], include_hidden: bool) -> String {
    if !has_in_view_motion_for_roots(roots.iter().copied(), include_hidden) {
        return String::new();
    }
    "<noscript><style>\n[data-op-in-view] {\n  animation-play-state: running !important;\n}\n</style></noscript>\n"
        .to_owned()
}

/// `<script setup>` statements that start in-view motion once the Vue
/// component is mounted and stop observing when it unmounts, or an empty
/// string when nothing animates in view.
pub(super) fn vue_setup(doc: &PenDocument) -> String {
    if !has_in_view_motion(doc) {
        return String::new();
    }
    format!(
        "import {{ onBeforeUnmount, onMounted }} from \"vue\";\n\n\
         {OBSERVE_IN_VIEW_MOTION}\n\
         let inViewObserver: IntersectionObserver | undefined;\n\
         onMounted(() => {{\n  inViewObserver = observeInViewMotion();\n}});\n\
         onBeforeUnmount(() => inViewObserver?.disconnect());\n"
    )
}

/// Instance-script statements that start in-view motion once the Svelte
/// component is mounted and stop observing when it is destroyed, or an
/// empty string when nothing animates in view.
pub(super) fn svelte_setup(doc: &PenDocument) -> String {
    if !has_in_view_motion(doc) {
        return String::new();
    }
    format!(
        "import {{ onMount }} from \"svelte\";\n\n\
         {OBSERVE_IN_VIEW_MOTION}\n\
         onMount(() => {{\n  const observer = observeInViewMotion();\n  \
         return () => observer.disconnect();\n}});\n"
    )
}

/// Observes every `data-op-in-view` element and plays, or rewinds, the CSS
/// animations its attribute names. Returns the observer so a component can
/// disconnect it; its `disconnect` also removes the probes and listeners
/// this function added.
///
/// Three behaviours sit on top of a plain `threshold: 0.1` observer, all from
/// the exporter's browser checks (`tools/check_export_in_view.py`):
///
/// * Preview's rule is by HEIGHT (`jian_core::motion::in_view::
///   intersects_viewport`), while an IntersectionObserver ratio is by AREA, so
///   the decision is made from the entry's rectangles. The thresholds are fine
///   steps so the callback re-evaluates while the page scrolls. Deliberate
///   deviation from Preview: a node taller than ten windows can never show
///   10% of its height, so it also starts once a tenth of the WINDOW height is
///   covered by it (late by at most the first step above 0, 0.1% of the node's
///   height; beyond about a thousand windows of height that step is already
///   more than a tenth of a window and such a node still never starts).
/// * A paused animation holds its first keyframe, so observing the animated
///   element would measure its TRANSFORMED box: a slide-in that starts
///   off-screen would never be reported and never start. Each element gets an
///   invisible probe with the same untransformed layout box (`offsetLeft`,
///   `offsetTop`, `offsetWidth` and `offsetHeight` ignore transforms) and the
///   observer watches the probes.
/// * Keyboard focus reveals an element and its animated ancestors at once,
///   without the authored delay, and an element that holds focus is neither
///   paused nor rewound when it leaves the window; the authored delay comes
///   back when a repeating element is finally rewound.
const OBSERVE_IN_VIEW_MOTION: &str = r#"function observeInViewMotion() {
  const started = new WeakMap();
  const authoredDelay = new WeakMap();
  const elementOf = new Map();
  const listeners = new AbortController();
  const observer = new IntersectionObserver((entries) => {
    for (const entry of entries) {
      const element = elementOf.get(entry.target);
      if (!element) continue;
      const height = entry.boundingClientRect.height;
      const windowHeight = entry.rootBounds?.height ?? window.innerHeight;
      const visible =
        entry.isIntersecting &&
        height > 0 &&
        (entry.intersectionRect.height / height >= 0.1 ||
          entry.intersectionRect.height >= 0.1 * windowHeight);
      const done = started.get(element) ?? new Set();
      started.set(element, done);
      for (const spec of (element.getAttribute("data-op-in-view") ?? "").split(" ")) {
        const [name, once] = spec.split(":");
        const animation = element
          .getAnimations()
          .find((item) => item instanceof CSSAnimation && item.animationName === name);
        if (!animation) continue;
        if (visible && !done.has(name)) {
          animation.play();
          done.add(name);
        } else if (!visible && once !== "once" && done.has(name)) {
          // A node that holds keyboard focus stays revealed: it is neither
          // paused nor rewound, so a focused control never fades out when it
          // scrolls away. It replays from the next leave once focus is gone.
          if (element.contains(document.activeElement)) continue;
          animation.pause();
          animation.currentTime = 0;
          done.delete(name);
          const delay = authoredDelay.get(animation);
          if (delay !== undefined) {
            animation.effect?.updateTiming({ delay });
            authoredDelay.delete(animation);
          }
        }
      }
    }
  }, { threshold: Array.from({ length: 110 }, (_, step) => (step < 10 ? step / 1000 : (step - 9) / 100)) });
  // Keep every probe on its element's untransformed box.
  const sync = () => {
    const boxes = [];
    for (const element of elementOf.values()) {
      boxes.push([element.offsetLeft, element.offsetTop, element.offsetWidth, element.offsetHeight]);
    }
    let index = 0;
    for (const probe of elementOf.keys()) {
      const [left, top, width, height] = boxes[index++];
      probe.style.left = `${left}px`;
      probe.style.top = `${top}px`;
      probe.style.width = `${width}px`;
      probe.style.height = `${height}px`;
    }
  };
  for (const element of document.querySelectorAll("[data-op-in-view]")) {
    if (!(element instanceof HTMLElement) || !element.parentNode) continue;
    const probe = document.createElement("span");
    probe.setAttribute("aria-hidden", "true");
    probe.setAttribute("data-op-in-view-probe", "");
    probe.style.cssText =
      "position:absolute;pointer-events:none;visibility:hidden;margin:0;padding:0;border:0";
    element.parentNode.insertBefore(probe, element);
    elementOf.set(probe, element);
  }
  sync();
  const resizes = typeof ResizeObserver === "function" ? new ResizeObserver(sync) : undefined;
  for (const [probe, element] of elementOf) {
    resizes?.observe(element);
    observer.observe(probe);
  }
  window.addEventListener("resize", sync, { signal: listeners.signal });
  // A focused control must be visible at once: start every in-view animation
  // of it and of its animated ancestors (an invisible container would still
  // hide it), ignoring their delays.
  document.addEventListener("focusin", (event) => {
    let node = event.target instanceof Element ? event.target : null;
    for (; node; node = node.parentElement) {
      const specs = node.getAttribute("data-op-in-view");
      if (specs === null) continue;
      const done = started.get(node) ?? new Set();
      started.set(node, done);
      for (const spec of specs.split(" ")) {
        const name = spec.split(":")[0];
        const animation = node
          .getAnimations()
          .find((item) => item instanceof CSSAnimation && item.animationName === name);
        if (!animation || done.has(name)) continue;
        authoredDelay.set(animation, animation.effect?.getTiming().delay ?? 0);
        animation.effect?.updateTiming({ delay: 0 });
        animation.play();
        done.add(name);
      }
    }
  }, { signal: listeners.signal });
  const disconnect = observer.disconnect.bind(observer);
  observer.disconnect = () => {
    disconnect();
    resizes?.disconnect();
    listeners.abort();
    for (const probe of elementOf.keys()) probe.remove();
  };
  return observer;
}
"#;

/// The HTML target exposes named clips to its own dispatcher and callers.
const MANUAL_MOTION: &str = r#"<script>
(() => {
  const running = new WeakMap();
  const selector = "[data-op-manual]";
  function clipTargets(root) {
    const targets = [...root.querySelectorAll(selector)];
    if (root.matches(selector)) targets.unshift(root);
    return targets;
  }

  // A mounted screen starts with fresh manual clips, as in Play.
  window.opResetManualMotion = root => {
    for (const target of clipTargets(root)) {
      const state = running.get(target);
      if (!state) continue;
      for (const animation of state.animations.values()) animation.cancel();
      target.style.animation = state.authored;
      running.delete(target);
    }
  };

  // From an event handler, call opPlayMotion(targetElement, clipId, mode).
  // The target may be a container. Modes: play, restart, reverse or stop.
  window.opPlayMotion = (root, id, mode = "play") => {
    if (!root || !["play", "restart", "reverse", "stop"].includes(mode)) return;
    for (const target of clipTargets(root)) {
      const specs = JSON.parse(target.getAttribute("data-op-manual"));
      const spec = specs.find(([clipId]) => clipId === id);
      if (!spec) continue;
      const [, name, declaration] = spec;
      let state = running.get(target);
      if (!state) {
        state = {authored: target.style.animation, animations: new Map()};
        running.set(target, state);
      }
      let animation = state.animations.get(name);
      if (mode === "stop") {
        animation?.cancel();
        continue;
      }
      if (mode === "play" && animation?.playState === "running") continue;
      if (!animation) {
        const previous = target.style.animation;
        target.style.animation = previous ? previous + ", " + declaration : declaration;
        animation = target.getAnimations().find(item => item.animationName === name);
        if (!animation) {
          target.style.animation = previous;
          continue;
        }
        state.animations.set(name, animation);
      }
      animation.cancel();
      animation.effect.updateTiming({ direction: mode === "reverse" ? "reverse" : "normal" });
      animation.play();
    }
  };
})();
</script>
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_focused_node_is_not_rewound_before_the_hide_branch_changes_state() {
        let leave = OBSERVE_IN_VIEW_MOTION
            .find("!visible && once !== \"once\" && done.has(name)")
            .expect("leave branch");
        let branch = &OBSERVE_IN_VIEW_MOTION[leave..];
        let guard = branch
            .find("element.contains(document.activeElement)) continue;")
            .expect("focus guard ends the leave branch early");
        let rewind = branch.find("animation.pause();").expect("rewind");
        assert!(guard < rewind, "the focus check must precede the rewind");
    }

    #[test]
    fn the_observer_watches_untransformed_probes_and_cleans_up_after_itself() {
        for needle in [
            "data-op-in-view-probe",
            "element.offsetLeft",
            "observer.observe(probe)",
            "document.addEventListener(\"focusin\"",
            "listeners.abort();",
            "probe.remove()",
            "updateTiming({ delay: 0 })",
        ] {
            assert!(OBSERVE_IN_VIEW_MOTION.contains(needle), "{needle}");
        }
    }
}
