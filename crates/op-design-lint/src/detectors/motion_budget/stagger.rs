//! Accumulated stagger across repeated siblings.
//!
//! A per-node delay can look harmless while a list of N siblings that each add
//! one step makes the last item start seconds late, so the screen reads as
//! empty. This module judges the sibling group as a whole.

use jian_ops_schema::motion::{Keyframe, MotionTrigger};
use jian_ops_schema::node::PenNode;

use crate::node_util::{children, node_id};

/// A stagger whose last sibling starts at or after this delay is reported.
pub(super) const STAGGER_TOTAL_LIMIT_MS: u64 = 600;

/// A stagger needs at least this many siblings sharing one animation preset.
const STAGGER_MIN_SIBLINGS: usize = 3;

/// Children of one parent that share a trigger and keyframes (the "preset").
struct SiblingGroup<'a> {
    trigger: MotionTrigger,
    keyframes: &'a [Keyframe],
    /// `(node id, delay)` in document order, one entry per child.
    members: Vec<(&'a str, u64)>,
}

/// One `(last sibling id, warning text)` per over-long stagger group among the
/// direct children of `parent`; empty when there is none.
pub(super) fn accumulated_stagger(parent: &PenNode) -> Vec<(String, String)> {
    let mut groups: Vec<SiblingGroup> = Vec::new();
    for child in children(parent) {
        let (_, Some(animations)) = child.motion_declarations() else {
            continue;
        };
        for animation in animations {
            let group = groups.iter_mut().find(|group| {
                group.trigger == animation.trigger && group.keyframes == animation.keyframes
            });
            let group = match group {
                Some(group) => group,
                None => {
                    groups.push(SiblingGroup {
                        trigger: animation.trigger,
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

fn warning_for(parent_id: &str, group: &SiblingGroup) -> Option<(String, String)> {
    if group.members.len() < STAGGER_MIN_SIBLINGS || !is_stagger(&group.members) {
        return None;
    }
    let (last_id, last_delay) = group
        .members
        .iter()
        .max_by_key(|(_, delay)| *delay)
        .copied()?;
    if last_delay < STAGGER_TOTAL_LIMIT_MS {
        return None;
    }
    let sibling_count = group.members.len();
    Some((
        last_id.to_owned(),
        format!(
            "`{parent_id}` staggers {sibling_count} sibling animations and the last one starts at {last_delay} ms (limit {STAGGER_TOTAL_LIMIT_MS} ms), so users see an empty screen while it waits; shorten the step between siblings or animate only the first few and show the rest at once"
        ),
    ))
}

/// Delays never go down in document order and are not all equal. Equal delays
/// are one deliberate beat, not a step that accumulates.
fn is_stagger(members: &[(&str, u64)]) -> bool {
    members.windows(2).all(|pair| pair[0].1 <= pair[1].1)
        && members.first().map(|first| first.1) != members.last().map(|last| last.1)
}
