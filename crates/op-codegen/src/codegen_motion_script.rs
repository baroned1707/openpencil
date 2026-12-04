//! Script half of the `inView` HTML export: it starts the animations that
//! `codegen_motion_css` declares paused when their node scrolls into view.

use super::codegen_motion_css;
use jian_ops_schema::PenDocument;

/// The `<script>` element for documents with `inView` animations, or an
/// empty string when there is none. Without the script the stylesheet leaves
/// every node at its authored values; reduced motion disables the animations
/// in CSS and needs no script.
pub(super) fn render(doc: &PenDocument) -> String {
    if !codegen_motion_css::has_in_view(doc) {
        return String::new();
    }
    format!("<script>\n{IN_VIEW_SCRIPT}\n</script>\n")
}

const IN_VIEW_SCRIPT: &str = r#"(function () {
  // Marks the document before first paint so the paused rules apply only
  // when this script runs; without it nodes show their authored values.
  document.documentElement.classList.add('op-in-view-js');
  function start() {
    var elements = document.querySelectorAll('[data-op-in-view]');
    // Without IntersectionObserver every node is shown at once, so the focus
    // listener below is attached only when the observer exists.
    if (!('IntersectionObserver' in window)) {
      for (var i = 0; i < elements.length; i++) elements[i].classList.add('op-in-view');
      return;
    }
    // Approximates Preview, which starts an inView animation when at least 10% of
    // the node's HEIGHT is inside the first screen frame (horizontal overlap
    // needed) and measures the node's layout box, never its transforms.
    //
    // A paused rule holds the first keyframe, so observing the animated element
    // would measure its TRANSFORMED box: a slide-in whose first keyframe is
    // off-screen would never be reported and never start. Each element gets an
    // invisible probe with the same untransformed layout box (offsetLeft,
    // offsetTop, offsetWidth, offsetHeight are unaffected by transforms) and
    // the observer watches the probes. The observed area is the browser window.
    // IntersectionObserver's own ratio is by AREA, so the decision is made here
    // from the entry's rectangles, by height, and the thresholds are fine steps
    // so the callback re-evaluates while the page scrolls.
    //
    // Deliberate deviation from Preview: a node taller than ten windows can
    // never show 10% of its height, so it also starts once a tenth of the
    // WINDOW height is covered by it. The callback only runs when a threshold
    // is crossed, so the start is late by at most 0.1% of the node's height
    // (the first step above 0). Beyond about a thousand windows of height that
    // first step is more than the tenth of a window, so such a node still
    // never starts.
    var thresholds = [];
    for (var fine = 0; fine < 10; fine++) thresholds.push(fine / 1000);
    for (var step = 1; step <= 100; step++) thresholds.push(step / 100);
    var elementOf = new Map();
    var pairs = [];
    function sync() {
      var boxes = [];
      for (var k = 0; k < pairs.length; k++) {
        var source = pairs[k].element;
        boxes.push([source.offsetLeft, source.offsetTop, source.offsetWidth, source.offsetHeight]);
      }
      for (var m = 0; m < pairs.length; m++) {
        var style = pairs[m].probe.style;
        style.left = boxes[m][0] + 'px';
        style.top = boxes[m][1] + 'px';
        style.width = boxes[m][2] + 'px';
        style.height = boxes[m][3] + 'px';
      }
    }
    function visibleEnough(entry) {
      return entry.isIntersecting && entry.boundingClientRect.height > 0 &&
        (entry.intersectionRect.height / entry.boundingClientRect.height >= 0.1 ||
         entry.intersectionRect.height >= 0.1 * (entry.rootBounds ? entry.rootBounds.height : window.innerHeight));
    }
    var observer = new IntersectionObserver(function (entries) {
      entries.forEach(function (entry) {
        var probe = entry.target;
        var element = elementOf.get(probe);
        if (visibleEnough(entry)) {
          element.classList.add('op-in-view');
          if (element.getAttribute('data-op-in-view') === 'once') observer.unobserve(probe);
        } else if (element.classList.contains('op-in-view')) {
          // A node that holds keyboard focus stays revealed: it is neither
          // hidden nor reset, so a focused control never fades out or flickers
          // when it scrolls away or is only partly visible. Known limitation:
          // if focus leaves it while it is off-screen, the next re-entry does
          // not replay; it replays from the following leave on.
          if (element.contains(document.activeElement)) return;
          // Back to the first keyframe for the repeat animations only, so a
          // mount animation or a once animation is not replayed. Removing the
          // class pauses the inView rule again, which holds the first
          // keyframe until the next entry. Accepted limitation: a once
          // animation still running when the node leaves stays paused and
          // resumes on re-entry; a finished one stays finished.
          element.classList.remove('op-in-view');
          // A repeat node gives up its focus reveal (and with it the dropped
          // delay) so the next entry replays as authored; a once node keeps
          // the class, or it would freeze mid-animation.
          if (element.getAttribute('data-op-in-view') === 'repeat') element.classList.remove('op-in-view-focus');
          if (typeof element.getAnimations === 'function') {
            var names = (element.getAttribute('data-op-in-view-repeat') || '').split(' ');
            element.getAnimations().forEach(function (animation) {
              if (names.indexOf(animation.animationName) >= 0) animation.currentTime = 0;
            });
          }
        }
      });
    }, { threshold: thresholds });
    for (var j = 0; j < elements.length; j++) {
      var element = elements[j];
      var probe = document.createElement('span');
      probe.setAttribute('aria-hidden', 'true');
      probe.setAttribute('data-op-in-view-probe', '');
      probe.style.cssText = 'position:absolute;pointer-events:none;visibility:hidden;margin:0;padding:0;border:0';
      element.parentNode.insertBefore(probe, element);
      elementOf.set(probe, element);
      pairs.push({ probe: probe, element: element });
    }
    sync();
    // Keep the probes on the elements' boxes when the layout changes.
    if (typeof ResizeObserver === 'function') {
      var resizes = new ResizeObserver(sync);
      for (var n = 0; n < pairs.length; n++) resizes.observe(pairs[n].element);
    }
    window.addEventListener('resize', sync);
    for (var q = 0; q < pairs.length; q++) observer.observe(pairs[q].probe);
    // A focused control must be visible at once: reveal it and every animated
    // ancestor (an invisible container would still hide it), ignoring delays.
    document.addEventListener('focusin', function (event) {
      for (var node = event.target; node && node.nodeType === 1; node = node.parentNode) {
        if (node.hasAttribute('data-op-in-view')) {
          node.classList.add('op-in-view');
          node.classList.add('op-in-view-focus');
        }
      }
    });
  }
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', start);
  else start();
})();"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_script_uses_the_focus_class_the_stylesheet_declares() {
        // Quoted, so a renamed class cannot hide inside a longer one such as
        // `op-in-view-focus-x`; the script writes the class as a string literal.
        let quoted = format!("'{}'", codegen_motion_css::IN_VIEW_FOCUS_CLASS);
        assert!(IN_VIEW_SCRIPT.contains(&quoted));
    }

    #[test]
    fn a_focused_node_stays_revealed_and_a_repeat_node_drops_the_focus_class_on_leaving() {
        // Token-level, not an exact line, so harmless reformatting keeps passing.
        let branch_start = IN_VIEW_SCRIPT
            .find("else if (element.classList.contains('op-in-view'))")
            .expect("leave branch");
        let branch_end = IN_VIEW_SCRIPT[branch_start..]
            .find("{ threshold: thresholds }")
            .expect("end of the observer callback")
            + branch_start;
        let branch = &IN_VIEW_SCRIPT[branch_start..branch_end];
        let guard = branch
            .find("contains(document.activeElement)")
            .expect("a node holding focus is checked in the leave branch");
        let hide = branch
            .find("remove('op-in-view')")
            .expect("leave branch hides the node");
        assert!(
            guard < hide,
            "the focus check must come before any state change"
        );
        assert!(
            branch.contains("contains(document.activeElement)) return;"),
            "the focus check must end the leave branch early, not guard an empty block"
        );
        assert!(branch.contains("remove('op-in-view-focus')"));
        assert_eq!(
            IN_VIEW_SCRIPT.matches("remove('op-in-view-focus')").count(),
            1
        );
    }
}
