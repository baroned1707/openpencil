//! One deterministic frame of document motion, with no live Preview.
//!
//! [`sample_motion_scene`] answers "what would Preview show `at_ms` after the
//! screen mounted?". It enters a throw-away [`PreviewSession`] on a clock it
//! controls, starts the lifecycle at t = 0, advances to `at_ms` in one step and
//! returns the animated scene. The document is never written.
//!
//! Because it runs the same session Preview runs, a sampled frame cannot drift
//! from what Preview paints: keyframe stops, easing, `delayMs`, `iterations`,
//! `fillMode`, the 32-track motion budget and reduced motion (document OR
//! host) all behave identically. Meaning of `at_ms`:
//!
//! * time counts from the lifecycle start; `mount` and `inView` animations both
//!   start at 0 (an `inView` node that is not inside the first root's bounds
//!   never starts, as in Preview);
//! * `delayMs` is respected (the first keyframe is held through the delay);
//! * hover / press / screen-transition motion is not sampled;
//! * under reduced motion the result is the stable state, not a mid frame.

use std::collections::BTreeMap;
use std::rc::Rc;

use jian_core::layout::measure::MeasureBackend;
use jian_ops_schema::motion::MotionPreference;
use op_editor_ui::layout_scene::LayoutScene;

use crate::error::PreviewEnterError;
use crate::session::PreviewSession;

/// The scene Preview would show `at_ms` after mount. `host_motion` is the
/// host's reduced-motion preference; the document's own `motion` setting is
/// honoured on top of it.
#[allow(clippy::too_many_arguments)]
pub fn sample_motion_scene(
    document: &jian_ops_schema::PenDocument,
    canvas_size: (f32, f32),
    active_theme: &BTreeMap<String, String>,
    active_page_index: usize,
    preserve_authored_geometry: bool,
    measure: Rc<dyn MeasureBackend>,
    host_motion: MotionPreference,
    at_ms: u64,
) -> Result<LayoutScene, PreviewEnterError> {
    let mut session = PreviewSession::enter_with_host_motion_preference(
        document,
        canvas_size,
        active_theme,
        active_page_index,
        preserve_authored_geometry,
        false,
        measure,
        op_preview_contracts::PreviewHostCapabilities::none(),
        host_motion,
        0,
    )?;
    session.play_lifecycle_to(at_ms);
    Ok(session.sampled_scene())
}

impl PreviewSession {
    /// Starts the lifecycle at t = 0 and advances a freshly entered session to
    /// `at_ms` in one step, so every mount / `inView` track lands on its frame
    /// at `at_ms`. Shared by [`sample_motion_scene`] and `review_at`.
    pub(crate) fn play_lifecycle_to(&mut self, at_ms: u64) {
        self.begin_lifecycle(0);
        // One observation at t = 0 starts the `inView` animations at 0, not at
        // `at_ms`; the single jump below then lands every track on its frame.
        let _ = self.sampled_scene();
        self.pump(at_ms);
    }

    /// The session's scene with live runtime state and animation applied: what
    /// [`PreviewSession::paint_scene`] would paint right now.
    pub fn sampled_scene(&self) -> LayoutScene {
        self.overlay_runtime_state(&self.scene)
    }
}

#[cfg(all(test, not(target_os = "windows")))]
#[path = "motion_sample_tests.rs"]
mod tests;
