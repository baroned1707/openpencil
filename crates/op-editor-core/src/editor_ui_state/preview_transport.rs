//! Unsaved state of the Preview transport bar (play / pause / seek / speed).
//!
//! The bar owns its own clock: `playhead_ms` moves only through the
//! transitions below, so a speed change can never make the position jump.
//! Every transition is a plain method with no window and no real clock;
//! time arrives as the `dt_ms` argument of [`PreviewTransportState::tick`].

/// Arrow-key step of the ruler, in milliseconds.
pub const STEP_MS: i64 = 100;
/// Page Up / Page Down step of the ruler, in milliseconds.
pub const PAGE_STEP_MS: i64 = 1000;

/// Which Preview the bar is driving.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PreviewTransportMode {
    /// Preview as it always was: 1x, interactive, plays once on entry.
    #[default]
    Live,
    /// A paused, non-interactive review session shown at `playhead_ms`.
    Review,
}

/// The playback speed presets; a closed set, so the bar cannot hold an odd rate.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PlaybackSpeed {
    /// 1x.
    #[default]
    Normal,
    /// 0.5x.
    Half,
    /// 0.25x.
    Quarter,
    /// 0.1x.
    Tenth,
}

impl PlaybackSpeed {
    /// Every preset, in the order the bar lists them.
    pub const PRESETS: [PlaybackSpeed; 4] = [
        PlaybackSpeed::Normal,
        PlaybackSpeed::Half,
        PlaybackSpeed::Quarter,
        PlaybackSpeed::Tenth,
    ];

    /// The speed as a multiplier, for display.
    pub fn factor(self) -> f64 {
        let (numerator, denominator) = self.ratio();
        numerator as f64 / denominator as f64
    }

    /// The speed as an exact `numerator / denominator`, so `tick` stays in integers.
    fn ratio(self) -> (u64, u64) {
        match self {
            PlaybackSpeed::Normal => (1, 1),
            PlaybackSpeed::Half => (1, 2),
            PlaybackSpeed::Quarter => (1, 4),
            PlaybackSpeed::Tenth => (1, 10),
        }
    }
}

/// The transport bar's state machine (mode, play / pause, playhead, speed).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewTransportState {
    /// Live or Review.
    pub mode: PreviewTransportMode,
    /// Whether time is advancing (Live plays on entry, so this starts true).
    pub playing: bool,
    /// Current position on the ruler, in milliseconds.
    pub playhead_ms: u64,
    /// Playback speed preset.
    pub speed: PlaybackSpeed,
    /// Whether the ruler is being dragged right now.
    pub dragging: bool,
    /// Ruler length; set by the owner of the state from the timeline projection.
    pub ruler_ms: u64,
    /// Unspent part of the last ticks, in `1 / denominator` milliseconds of the
    /// current speed, so slow playback with short frames still advances.
    remainder: u64,
}

impl Default for PreviewTransportState {
    fn default() -> Self {
        Self {
            mode: PreviewTransportMode::Live,
            playing: true,
            playhead_ms: 0,
            speed: PlaybackSpeed::Normal,
            dragging: false,
            ruler_ms: 0,
            remainder: 0,
        }
    }
}

impl PreviewTransportState {
    /// Set the ruler length (after the document's animations changed) and
    /// pull the playhead back inside it.
    pub fn set_ruler_ms(&mut self, ruler_ms: u64) {
        self.ruler_ms = ruler_ms;
        if self.playhead_ms > ruler_ms {
            self.playhead_ms = ruler_ms;
            self.remainder = 0;
        }
    }

    /// Stop at the current playhead; Live becomes Review.
    pub fn pause(&mut self) {
        self.mode = PreviewTransportMode::Review;
        self.playing = false;
    }

    /// Start advancing. Pressing play on a finished ruler starts it over,
    /// otherwise the button would do nothing.
    pub fn play(&mut self) {
        if self.is_at_end() {
            self.playhead_ms = 0;
            self.remainder = 0;
        }
        self.playing = true;
    }

    /// Pause when playing, play when paused.
    pub fn toggle_play(&mut self) {
        if self.playing {
            self.pause();
        } else {
            self.play();
        }
    }

    /// Go back to 0, keeping the mode and the play / pause state.
    pub fn restart(&mut self) {
        self.playhead_ms = 0;
        self.remainder = 0;
    }

    /// Move the playhead to `ms` (clamped to the ruler) and enter Review,
    /// keeping the play / pause state it had.
    pub fn seek(&mut self, ms: u64) {
        self.mode = PreviewTransportMode::Review;
        self.playhead_ms = ms.min(self.ruler_ms);
        self.remainder = 0;
    }

    /// The ruler drag started.
    pub fn begin_drag(&mut self) {
        self.dragging = true;
    }

    /// The ruler drag ended.
    pub fn end_drag(&mut self) {
        self.dragging = false;
    }

    /// Pick a speed preset. Anything other than 1x enters Review; the playhead never moves
    /// (only the sub-millisecond remainder is dropped, as its unit belongs to the old speed).
    pub fn set_speed(&mut self, speed: PlaybackSpeed) {
        self.speed = speed;
        self.remainder = 0;
        if speed != PlaybackSpeed::Normal {
            self.mode = PreviewTransportMode::Review;
        }
    }

    /// Advance by `dt_ms` of real time. Only a playing Review moves: the
    /// playhead gains `dt_ms * speed` whole milliseconds, the fraction is carried
    /// to the next tick, and playback stops at the ruler end.
    pub fn tick(&mut self, dt_ms: u64) {
        if self.mode != PreviewTransportMode::Review || !self.playing {
            return;
        }
        let (numerator, denominator) = self.speed.ratio();
        let scaled = dt_ms
            .saturating_mul(numerator)
            .saturating_add(self.remainder);
        self.remainder = scaled % denominator;
        self.playhead_ms = self
            .playhead_ms
            .saturating_add(scaled / denominator)
            .min(self.ruler_ms);
        if self.playhead_ms >= self.ruler_ms {
            self.playing = false;
            self.remainder = 0;
        }
    }

    /// Leave Review: a fresh Live entry (playing from 0 at 1x).
    pub fn to_live(&mut self) {
        self.mode = PreviewTransportMode::Live;
        self.playhead_ms = 0;
        self.remainder = 0;
        self.playing = true;
        self.speed = PlaybackSpeed::Normal;
        self.dragging = false;
    }

    /// Arrow keys: move by `delta_ms` (negative goes back), with `seek` semantics.
    pub fn step_by(&mut self, delta_ms: i64) {
        let target_ms = (i128::from(self.playhead_ms) + i128::from(delta_ms)).max(0);
        self.seek(u64::try_from(target_ms).unwrap_or(u64::MAX));
    }

    /// Home key: seek to 0.
    pub fn jump_to_start(&mut self) {
        self.seek(0);
    }

    /// End key: seek to the end of the ruler.
    pub fn jump_to_end(&mut self) {
        self.seek(self.ruler_ms);
    }

    /// Whether the playhead sits on the end of a non-empty ruler.
    fn is_at_end(&self) -> bool {
        self.ruler_ms > 0 && self.playhead_ms >= self.ruler_ms
    }
}

#[cfg(test)]
#[path = "preview_transport_tests.rs"]
mod tests;
