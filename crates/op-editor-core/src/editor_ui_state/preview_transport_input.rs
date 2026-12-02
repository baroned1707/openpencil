//! Pure input vocabulary of the Preview transport bar: what a point on the bar
//! means, what a key does, and the strip-row paging both rely on. No widget
//! type is involved, so hosts and the host-core controller can share it without
//! reaching into the widget layer (the bar's widget re-exports these names).

use super::preview_transport::{PlaybackSpeed, PAGE_STEP_MS, STEP_MS};
use jian_core::gesture::{KeyValue, NamedKey};

/// How many node rows the strips area shows at most.
pub const MAX_VISIBLE_ROWS: usize = 4;

/// What a point on the bar means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransportHit {
    /// The play / pause toggle.
    PlayPause,
    /// The restart button.
    Restart,
    /// The button that leaves Review (only present in Review).
    Live,
    /// One of the speed segments.
    Speed(PlaybackSpeed),
    /// The ruler, at this time in milliseconds (clamped to the ruler).
    RulerAt(u64),
    /// The reduced-motion chip.
    Chip,
    /// Nothing interactive.
    None,
}

/// What a key does to the transport; the caller applies it to its state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransportKeyAction {
    /// Space: play when paused, pause when playing.
    TogglePlay,
    /// Arrow and Page keys: move the playhead by this many milliseconds.
    StepBy(i64),
    /// Home: jump to the start of the ruler.
    JumpToStart,
    /// End: jump to the end of the ruler.
    JumpToEnd,
}

/// The highest `scroll_rows` that still fills the visible rows.
pub fn max_scroll_rows(strip_count: usize) -> usize {
    strip_count.saturating_sub(MAX_VISIBLE_ROWS)
}

/// The keyboard contract of the bar. Space toggles play; Left / Right step 100 ms
/// (Shift makes it a page step); Page Up / Page Down step 1 s forward / back;
/// Home / End jump to the ends. Whether the bar has focus is the host's decision.
pub fn key_to_action(key: &KeyValue, shift: bool) -> Option<TransportKeyAction> {
    let arrow_step = if shift { PAGE_STEP_MS } else { STEP_MS };
    match key {
        KeyValue::Named(NamedKey::Space) | KeyValue::Char(' ') => {
            Some(TransportKeyAction::TogglePlay)
        }
        KeyValue::Named(NamedKey::ArrowLeft) => Some(TransportKeyAction::StepBy(-arrow_step)),
        KeyValue::Named(NamedKey::ArrowRight) => Some(TransportKeyAction::StepBy(arrow_step)),
        KeyValue::Named(NamedKey::PageUp) => Some(TransportKeyAction::StepBy(PAGE_STEP_MS)),
        KeyValue::Named(NamedKey::PageDown) => Some(TransportKeyAction::StepBy(-PAGE_STEP_MS)),
        KeyValue::Named(NamedKey::Home) => Some(TransportKeyAction::JumpToStart),
        KeyValue::Named(NamedKey::End) => Some(TransportKeyAction::JumpToEnd),
        _ => None,
    }
}
