//! A paused second session for reviewing motion at one moment.
//!
//! [`PreviewSession::review_at`] answers "show me this Preview `at_ms` after
//! the screen mounted, as the same host would paint it". It builds a fresh
//! session from the receiver's reset seed, so canvas size, theme, page,
//! `presenting`, host capabilities and the host motion preference all match
//! Live. The returned session is paused, which freezes its clock but not its
//! frame: the host paints it through the same `paint_framed` path it uses for
//! Live and gets the pumped frame.
//!
//! Unlike [`crate::sample_motion_scene`], which enters with `presenting =
//! false` and no host capabilities, this reuses the seed's values; the two
//! return the same animated frame whenever the seed carries those defaults.

use crate::error::PreviewEnterError;
use crate::session::PreviewSession;

impl PreviewSession {
    /// A new session built from this one's reset seed, lifecycle started at 0
    /// and advanced to `at_ms`, then paused. The receiver is left unchanged.
    ///
    /// A paused session ignores `pump` and `set_now_ms`, so seeking again means
    /// calling `review_at` with the new time (going backward works the same).
    pub fn review_at(&self, at_ms: u64) -> Result<PreviewSession, PreviewEnterError> {
        let seed = self.reset_seed.clone();
        let mut review = PreviewSession::enter_with_host_motion_preference(
            &seed.document,
            seed.canvas_size,
            &seed.active_theme,
            seed.active_page_index,
            seed.preserve_authored_geometry,
            seed.presenting,
            seed.measure,
            seed.host_capabilities,
            seed.host_motion_preference,
            0,
        )?;
        review.asset_source_identity = self.asset_source_identity;
        review.play_lifecycle_to(at_ms);
        review.pause();
        Ok(review)
    }

    /// Move a review session forward to `at_ms` by pumping it, without the
    /// rebuild `review_at` costs. A paused session ignores `pump`, so this
    /// resumes it for the one jump and pauses it again; the session stays
    /// frozen between calls. Going backward is not supported here: the lifecycle
    /// only runs forward, so a caller seeking back builds a new session with
    /// `review_at`. A time at or before the current one changes nothing.
    pub fn review_advance_to(&mut self, at_ms: u64) {
        self.resume();
        self.pump(at_ms);
        self.pause();
    }
}

#[cfg(all(test, not(target_os = "windows")))]
#[path = "review_tests.rs"]
mod tests;
