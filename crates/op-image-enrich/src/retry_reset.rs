//! The node a retry starts from.
//!
//! A search that failed leaves its slot either as a visible fallback tile or
//! as a node carrying the failure sentinel. Before the slot is searched again
//! it is put back into the state it had before that failure, so a successful
//! retry leaves no fallback name, `explain` or tile children behind. The
//! `--enrich-images` CLI and the MCP `enrich_images` tool both retry through
//! this one function.

use jian_ops_schema::node::PenNode;
use jian_ops_schema::style::{PenFill, SolidFillBody};

use crate::fallback_policy::{restore_image_fallback_node, SEARCH_FAILED_PLACEHOLDER_SRC};
use crate::targets::ImageRequestMode;

/// `node` as it must look right before a retry of a `mode` slot.
///
/// A fallback tile is converted back into the image slot it came from. Any
/// other node keeps its shape; for a search slot the failure sentinel (an
/// image `src` or an image-fill url) is cleared, while a `Generate` slot is
/// returned unchanged because generation is never retried as a stock search.
pub fn retry_reset_node(node: &PenNode, mode: ImageRequestMode) -> PenNode {
    if let Some(restored) = restore_image_fallback_node(node) {
        return restored;
    }
    let mut reset = node.clone();
    if mode == ImageRequestMode::Generate {
        return reset;
    }
    match &mut reset {
        PenNode::Image(image) => image.src = "".into(),
        PenNode::Frame(frame) => reset_failure_fills(frame.container.fill.as_mut()),
        PenNode::Rectangle(rectangle) => {
            reset_failure_fills(rectangle.container.fill.as_mut());
        }
        _ => {}
    }
    reset
}

fn reset_failure_fills(fills: Option<&mut Vec<PenFill>>) {
    let Some(fills) = fills else {
        return;
    };
    for fill in fills {
        if matches!(
            fill,
            PenFill::Image(image) if image.url == SEARCH_FAILED_PLACEHOLDER_SRC
        ) {
            *fill = PenFill::Solid(SolidFillBody {
                color: "#D1D5DB".to_string(),
                explain: None,
                opacity: None,
                blend_mode: None,
            });
        }
    }
}
