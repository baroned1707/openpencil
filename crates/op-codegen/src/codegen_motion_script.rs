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
    if (!('IntersectionObserver' in window)) {
      for (var i = 0; i < elements.length; i++) elements[i].classList.add('op-in-view');
      return;
    }
    // Approximates Preview, which starts an inView animation when at least 10% of
    // the node's height is inside the first screen frame (horizontal overlap needed).
    // Here the observed area is the browser window and the ratio is by area, not height.
    var observer = new IntersectionObserver(function (entries) {
      entries.forEach(function (entry) {
        var element = entry.target;
        if (entry.isIntersecting) {
          element.classList.add('op-in-view');
          if (element.getAttribute('data-op-in-view') === 'once') observer.unobserve(element);
        } else if (element.classList.contains('op-in-view')) {
          // Back to the first keyframe for the repeat animations only, so a
          // mount animation or a once animation is not replayed. Removing the
          // class pauses the inView rule again, which holds the first
          // keyframe until the next entry. Accepted limitation: a once
          // animation still running when the node leaves stays paused and
          // resumes on re-entry; a finished one stays finished.
          element.classList.remove('op-in-view');
          if (typeof element.getAnimations === 'function') {
            var names = (element.getAttribute('data-op-in-view-repeat') || '').split(' ');
            element.getAnimations().forEach(function (animation) {
              if (names.indexOf(animation.animationName) >= 0) animation.currentTime = 0;
            });
          }
        }
      });
    }, { threshold: 0.1 });
    for (var j = 0; j < elements.length; j++) observer.observe(elements[j]);
  }
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', start);
  else start();
})();"#;
