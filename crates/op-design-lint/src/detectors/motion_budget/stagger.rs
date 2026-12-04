//! Accumulated stagger across repeated siblings.
//!
//! A per-node delay can look harmless while a list of N siblings that each add
//! one step makes the last item start seconds late, so the screen reads as
//! empty. This module judges the sibling group as a whole.

use jian_ops_schema::motion::{Keyframe, MotionTrigger};
use jian_ops_schema::node::PenNode;

use crate::node_util::{children, node_id};

/// A stagger whose last sibling starts after this delay is reported; a last
/// delay of exactly this value is the cap the interactivity skill recommends.
pub(super) const STAGGER_TOTAL_LIMIT_MS: u64 = 600;

/// A stagger needs at least this many siblings sharing one animation preset.
const STAGGER_MIN_SIBLINGS: usize = 3;

/// Children of one parent that share a trigger, repeat policy and keyframes
/// (the "preset"). A repeating and a once-only `inView` animation behave
/// differently, so they never share a group.
struct SiblingGroup<'a> {
    trigger: MotionTrigger,
    once: bool,
    keyframes: &'a [Keyframe],
    /// `(node id, delay)` in document order, one entry per child.
    members: Vec<(&'a str, u64)>,
}

/// One over-long stagger group found among the direct children of a parent.
pub(super) struct StaggerWarning {
    /// The sibling that starts last.
    pub(super) last_sibling_id: String,
    /// Its delay, the largest in the group.
    pub(super) last_delay_ms: u64,
    pub(super) reason: String,
}

/// One warning per over-long stagger group among the direct children of
/// `parent`; empty when there is none.
pub(super) fn accumulated_stagger(parent: &PenNode) -> Vec<StaggerWarning> {
    let mut groups: Vec<SiblingGroup> = Vec::new();
    for child in children(parent) {
        let (_, Some(animations)) = child.motion_declarations() else {
            continue;
        };
        for animation in animations {
            let group = groups.iter_mut().find(|group| {
                group.trigger == animation.trigger
                    && group.once == animation.once
                    && group.keyframes == animation.keyframes
            });
            let group = match group {
                Some(group) => group,
                None => {
                    groups.push(SiblingGroup {
                        trigger: animation.trigger,
                        once: animation.once,
                        keyframes: &animation.keyframes,
                        members: Vec::new(),
                    });
                    groups.last_mut().expect("group was just pushed")
                }
            };
            let child_id = node_id(child);
            match group.members.last_mut() {
                // A child can carry the same preset twice; keep its latest start.
                Some((last_id, delay)) if *last_id == child_id => {
                    *delay = (*delay).max(animation.delay_ms);
                }
                _ => group.members.push((child_id, animation.delay_ms)),
            }
        }
    }
    groups
        .iter()
        .filter_map(|group| warning_for(node_id(parent), group))
        .collect()
}

fn warning_for(parent_id: &str, group: &SiblingGroup) -> Option<StaggerWarning> {
    if group.members.len() < STAGGER_MIN_SIBLINGS || !is_stagger(&group.members) {
        return None;
    }
    let (last_id, last_delay) = group
        .members
        .iter()
        .max_by_key(|(_, delay)| *delay)
        .copied()?;
    if last_delay <= STAGGER_TOTAL_LIMIT_MS {
        return None;
    }
    let sibling_count = group.members.len();
    Some(StaggerWarning {
        last_sibling_id: last_id.to_owned(),
        last_delay_ms: last_delay,
        reason: format!(
            "`{parent_id}` staggers {sibling_count} sibling animations and the last one starts at {last_delay} ms, above {STAGGER_TOTAL_LIMIT_MS} ms, so users see an empty screen while it waits; shorten the step between siblings or animate only the first few and show the rest at once"
        ),
    })
}

/// Delays never go down in document order and rise in at least
/// `STAGGER_MIN_SIBLINGS - 1` separate steps. Equal delays are one beat, so
/// `[0, 0, 900]` (two items together, one deliberate late item) is not a
/// stagger, while `[0, 0, 300, 600]` and `[0, 300, 600]` are.
fn is_stagger(members: &[(&str, u64)]) -> bool {
    let never_down = members.windows(2).all(|pair| pair[0].1 <= pair[1].1);
    let rising_steps = members
        .windows(2)
        .filter(|pair| pair[0].1 < pair[1].1)
        .count();
    never_down && rising_steps >= STAGGER_MIN_SIBLINGS - 1
}
