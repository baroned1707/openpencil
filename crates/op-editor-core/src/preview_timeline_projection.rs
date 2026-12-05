//! The Preview transport bar's strip layout: a read-only projection of node
//! declarations onto absolute integer time.
//!
//! There is no timeline object in the document: the transport bar lays every
//! node animation under one root out on absolute time, whatever its trigger.
//! Projecting never writes anything back to the document. The editable motion
//! timeline panel uses the trigger-scoped `motion_timeline_projection` instead.

use crate::pen_node_ext::PenNodeExt;
use jian_ops_schema::motion::{MotionTrigger, NodeAnimation};
use jian_ops_schema::node::PenNode;

/// One animation laid out on the timeline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimelineStrip {
    /// Id of the node that declares the animation.
    pub node_id: String,
    /// Index into the node's `animations`.
    pub animation_index: usize,
    /// What starts the animation; strips of every trigger are projected.
    pub trigger: MotionTrigger,
    /// `delayMs`: when the first iteration starts.
    pub start_ms: u64,
    /// `durationMs`: the length of one iteration.
    pub iteration_ms: u64,
    /// `delayMs + durationMs * iterations`. A declaration with zero
    /// `iterations` never plays, so its strip is empty (`end_ms == start_ms`).
    pub end_ms: u64,
}

/// Every strip under one root, plus the ruler length that covers them.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TimelineProjection {
    /// Strips in document order (a node's own animations, then its children).
    pub strips: Vec<TimelineStrip>,
    /// The latest strip end; 0 when there are no strips.
    pub ruler_ms: u64,
}

/// Project every animation under `root` (the root itself included) onto the
/// timeline. Visibility is not considered: a hidden node still gets strips.
pub fn project(root: &PenNode) -> TimelineProjection {
    let mut strips = Vec::new();
    collect(root, &mut strips);
    let ruler_ms = strips.iter().map(|strip| strip.end_ms).max().unwrap_or(0);
    TimelineProjection { strips, ruler_ms }
}

/// Lay out one animation declaration (saturating, so huge values cannot wrap).
fn strip(node_id: &str, animation_index: usize, animation: &NodeAnimation) -> TimelineStrip {
    let total_play_ms = animation
        .duration_ms
        .saturating_mul(match animation.iterations {
            // An endless animation is drawn as one iteration; the strip has no
            // finite end to show.
            jian_ops_schema::motion::Iterations::Count(count) => u64::from(count),
            jian_ops_schema::motion::Iterations::Infinite => 1,
        });
    TimelineStrip {
        node_id: node_id.to_owned(),
        animation_index,
        trigger: animation.trigger,
        start_ms: animation.delay_ms,
        iteration_ms: animation.duration_ms,
        end_ms: animation.delay_ms.saturating_add(total_play_ms),
    }
}

/// Append the strips of `node`, then of its descendants, in document order.
fn collect(node: &PenNode, out: &mut Vec<TimelineStrip>) {
    if let Some(animations) = node.motion_declarations().1 {
        for (index, animation) in animations.iter().enumerate() {
            out.push(strip(node.id_str(), index, animation));
        }
    }
    for child in node.children().into_iter().flatten() {
        collect(child, out);
    }
}

#[cfg(test)]
#[path = "preview_timeline_projection_tests.rs"]
mod tests;
