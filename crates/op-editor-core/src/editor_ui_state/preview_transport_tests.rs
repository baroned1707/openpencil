//! Tests for the Preview transport state machine (no window, no real clock).

use super::*;

/// A Live transport over a ruler of `ruler_ms`.
fn transport(ruler_ms: u64) -> PreviewTransportState {
    let mut state = PreviewTransportState::default();
    state.set_ruler_ms(ruler_ms);
    state
}

/// A Review transport that is playing at `playhead_ms`.
fn playing_review(ruler_ms: u64, playhead_ms: u64) -> PreviewTransportState {
    let mut state = transport(ruler_ms);
    state.seek(playhead_ms);
    state
}

#[test]
fn default_is_a_playing_live_at_zero_and_1x() {
    let state = PreviewTransportState::default();
    assert_eq!(state.mode, PreviewTransportMode::Live);
    assert!(state.playing);
    assert_eq!(state.playhead_ms, 0);
    assert_eq!(state.speed, PlaybackSpeed::Normal);
    assert!(!state.dragging);
    assert_eq!(state.ruler_ms, 0);
}

#[test]
fn pause_enters_review_at_the_current_playhead() {
    let mut state = transport(2000);
    state.playhead_ms = 640;
    state.pause();
    assert_eq!(state.mode, PreviewTransportMode::Review);
    assert!(!state.playing);
    assert_eq!(state.playhead_ms, 640);
}

#[test]
fn play_and_toggle_play_flip_the_playing_flag() {
    let mut state = playing_review(2000, 500);
    state.toggle_play();
    assert!(!state.playing);
    assert_eq!(state.mode, PreviewTransportMode::Review);
    state.toggle_play();
    assert!(state.playing);
    state.play();
    assert!(state.playing);
    assert_eq!(state.playhead_ms, 500);
}

#[test]
fn toggle_play_in_live_pauses_into_review() {
    let mut state = transport(2000);
    state.toggle_play();
    assert_eq!(state.mode, PreviewTransportMode::Review);
    assert!(!state.playing);
}

#[test]
fn play_on_a_finished_ruler_starts_over() {
    let mut state = playing_review(1000, 0);
    state.tick(5000);
    assert!(!state.playing);
    state.play();
    assert!(state.playing);
    assert_eq!(state.playhead_ms, 0);
}

#[test]
fn restart_zeroes_the_playhead_and_keeps_mode_and_playing() {
    let mut playing = playing_review(2000, 900);
    playing.restart();
    assert_eq!(playing.playhead_ms, 0);
    assert_eq!(playing.mode, PreviewTransportMode::Review);
    assert!(playing.playing);

    let mut paused = playing_review(2000, 900);
    paused.pause();
    paused.restart();
    assert_eq!(paused.playhead_ms, 0);
    assert!(!paused.playing);
}

#[test]
fn seek_clamps_to_the_ruler_and_enters_review() {
    let mut state = transport(1500);
    state.seek(900);
    assert_eq!(state.playhead_ms, 900);
    assert_eq!(state.mode, PreviewTransportMode::Review);
    state.seek(99_999);
    assert_eq!(state.playhead_ms, 1500);
}

#[test]
fn seek_while_playing_keeps_playing() {
    let mut state = transport(2000);
    assert!(state.playing);
    state.seek(700);
    assert!(state.playing);
    state.seek(300);
    assert!(state.playing);
}

#[test]
fn seek_while_paused_keeps_paused() {
    let mut state = transport(2000);
    state.pause();
    state.seek(700);
    assert!(!state.playing);
    assert_eq!(state.playhead_ms, 700);
}

#[test]
fn drag_flag_follows_begin_and_end() {
    let mut state = transport(2000);
    state.begin_drag();
    assert!(state.dragging);
    state.end_drag();
    assert!(!state.dragging);
}

#[test]
fn set_speed_other_than_1x_enters_review_without_moving_the_playhead() {
    let mut state = transport(2000);
    state.playhead_ms = 420;
    state.set_speed(PlaybackSpeed::Quarter);
    assert_eq!(state.mode, PreviewTransportMode::Review);
    assert_eq!(state.speed, PlaybackSpeed::Quarter);
    assert_eq!(state.playhead_ms, 420);
}

#[test]
fn set_speed_1x_from_live_stays_live() {
    let mut state = transport(2000);
    state.set_speed(PlaybackSpeed::Normal);
    assert_eq!(state.mode, PreviewTransportMode::Live);
}

#[test]
fn changing_speed_mid_playback_never_changes_the_playhead() {
    let mut state = playing_review(10_000, 0);
    state.tick(1000);
    assert_eq!(state.playhead_ms, 1000);
    for speed in PlaybackSpeed::PRESETS {
        let before = state.playhead_ms;
        state.set_speed(speed);
        assert_eq!(
            state.playhead_ms, before,
            "speed {speed:?} moved the playhead"
        );
        assert!(state.playing);
    }
}

#[test]
fn tick_advances_by_the_whole_milliseconds_of_the_scaled_delta() {
    // (speed, dt_ms, expected advance); the fraction is carried, not rounded.
    let table = [
        (PlaybackSpeed::Normal, 16, 16),
        (PlaybackSpeed::Half, 16, 8),
        (PlaybackSpeed::Half, 15, 7),
        (PlaybackSpeed::Quarter, 16, 4),
        (PlaybackSpeed::Quarter, 10, 2),
        (PlaybackSpeed::Tenth, 16, 1),
        (PlaybackSpeed::Tenth, 14, 1),
        (PlaybackSpeed::Tenth, 4, 0),
    ];
    for (speed, dt_ms, expected) in table {
        let mut state = playing_review(100_000, 1000);
        state.set_speed(speed);
        state.tick(dt_ms);
        assert_eq!(state.playhead_ms, 1000 + expected, "{speed:?} dt {dt_ms}");
    }
}

#[test]
fn slow_playback_with_short_frames_still_moves_the_playhead() {
    let mut state = playing_review(100_000, 1000);
    state.set_speed(PlaybackSpeed::Tenth);
    for _ in 0..250 {
        state.tick(4);
    }
    assert_eq!(state.playhead_ms, 1100);
}

#[test]
fn the_tick_remainder_does_not_depend_on_how_time_is_split() {
    let mut whole = playing_review(100_000, 0);
    whole.set_speed(PlaybackSpeed::Quarter);
    whole.tick(1000);
    let mut split = playing_review(100_000, 0);
    split.set_speed(PlaybackSpeed::Quarter);
    for _ in 0..100 {
        split.tick(10);
    }
    assert_eq!(split.playhead_ms, whole.playhead_ms);
}

#[test]
fn seek_restart_and_to_live_clear_the_tick_remainder() {
    let carried = || {
        let mut state = playing_review(100_000, 1000);
        state.set_speed(PlaybackSpeed::Tenth);
        state.tick(9); // carries 9 / 10 of a millisecond
        state
    };
    // One more 1 ms tick would complete the carried millisecond if it survived.
    let mut seeked = carried();
    seeked.seek(2000);
    seeked.tick(1);
    assert_eq!(seeked.playhead_ms, 2000);

    let mut restarted = carried();
    restarted.restart();
    restarted.tick(1);
    assert_eq!(restarted.playhead_ms, 0);

    // A fresh Live entry equals a default state (the remainder is part of equality).
    let mut live_again = carried();
    live_again.to_live();
    assert_eq!(live_again, transport(100_000));
}

#[test]
fn tick_does_nothing_in_live_or_while_paused() {
    let mut live = transport(2000);
    live.tick(500);
    assert_eq!(live.playhead_ms, 0);

    let mut paused = playing_review(2000, 100);
    paused.pause();
    paused.tick(500);
    assert_eq!(paused.playhead_ms, 100);
}

#[test]
fn reaching_the_end_stops_playback_at_the_ruler() {
    let mut state = playing_review(1000, 900);
    state.tick(500);
    assert_eq!(state.playhead_ms, 1000);
    assert!(!state.playing);
    assert_eq!(state.mode, PreviewTransportMode::Review);
    state.tick(500);
    assert_eq!(state.playhead_ms, 1000);
}

#[test]
fn to_live_resets_to_a_fresh_live_entry() {
    let mut state = playing_review(2000, 800);
    state.set_speed(PlaybackSpeed::Tenth);
    state.pause();
    state.begin_drag();
    state.to_live();
    assert_eq!(state.mode, PreviewTransportMode::Live);
    assert_eq!(state.playhead_ms, 0);
    assert!(state.playing);
    assert_eq!(state.speed, PlaybackSpeed::Normal);
    assert!(!state.dragging);
    assert_eq!(state.ruler_ms, 2000);
}

#[test]
fn step_by_moves_with_seek_semantics_and_clamps_both_ends() {
    let mut state = playing_review(1000, 500);
    state.pause();
    state.step_by(STEP_MS);
    assert_eq!(state.playhead_ms, 600);
    assert!(!state.playing);
    state.step_by(-PAGE_STEP_MS);
    assert_eq!(state.playhead_ms, 0);
    state.step_by(PAGE_STEP_MS * 5);
    assert_eq!(state.playhead_ms, 1000);
    state.step_by(i64::MIN);
    assert_eq!(state.playhead_ms, 0);
    state.step_by(i64::MAX);
    assert_eq!(state.playhead_ms, 1000);
}

#[test]
fn step_by_from_live_enters_review_and_keeps_playing() {
    let mut state = transport(1000);
    state.step_by(STEP_MS);
    assert_eq!(state.mode, PreviewTransportMode::Review);
    assert!(state.playing);
}

#[test]
fn jump_to_start_and_end_use_seek_semantics() {
    let mut state = playing_review(1000, 400);
    state.jump_to_end();
    assert_eq!(state.playhead_ms, 1000);
    assert!(state.playing);
    state.jump_to_start();
    assert_eq!(state.playhead_ms, 0);
    assert!(state.playing);
}

#[test]
fn shrinking_the_ruler_pulls_the_playhead_back_inside() {
    let mut state = playing_review(2000, 1800);
    state.set_ruler_ms(1000);
    assert_eq!(state.playhead_ms, 1000);
}

#[test]
fn speed_factors_match_the_presets() {
    let factors: Vec<f64> = PlaybackSpeed::PRESETS.iter().map(|s| s.factor()).collect();
    assert_eq!(factors, vec![1.0, 0.5, 0.25, 0.1]);
}
