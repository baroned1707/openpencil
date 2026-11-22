//! Deterministic synthetic `.op` documents shaped like the large real document
//! that wedged the live MCP server (about 30k nodes, ~680 top-level frames,
//! nesting up to ~12, a few thousand text nodes, no embedded image payloads).
//!
//! The generator exists so the timing harness can run in CI without the owner's
//! file: `frames` scales the node count linearly, so a 1x and a 2x document can
//! be timed against each other to catch a quadratic blow-up.

use serde_json::{json, Value};

/// How many nodes a top-level frame holds, cycled by frame index. The mean is
/// 44, which gives about 30k nodes for 680 frames (the real document's mean).
const FRAME_SIZES: [usize; 6] = [1, 1, 12, 40, 80, 130];

const ICON_NAMES: [&str; 5] = ["search", "home", "heart", "user", "settings"];

/// Deepest chain of nested frames a "big" frame carries.
const DEEP_CHAIN: usize = 12;

/// Deterministic pseudo-random stream (no `rand` dependency, stable output).
struct Lcg(u64);

impl Lcg {
    fn next(&mut self, bound: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) % bound.max(1)
    }
}

/// What to generate.
#[derive(Debug, Clone, Copy)]
pub(crate) struct SynthShape {
    /// Top-level frames in total, spread over `pages`.
    pub frames: usize,
    /// 1 = the real document's shape (root `children`, no `pages` array).
    pub pages: usize,
}

impl SynthShape {
    /// The real document's shape: one page, 680 frames.
    pub(crate) const REAL: SynthShape = SynthShape {
        frames: 680,
        pages: 1,
    };

    /// This shape with `1 / divisor` of the frames.
    pub(crate) fn scaled_down(self, divisor: usize) -> SynthShape {
        SynthShape {
            frames: self.frames / divisor,
            pages: self.pages,
        }
    }
}

/// The document JSON text for `shape`.
pub(crate) fn synthetic_document_source(shape: SynthShape) -> String {
    let mut rng = Lcg(0x5eed_1234_abcd_0001);
    let mut next_id = 1u64;
    let mut frames: Vec<Value> = (0..shape.frames)
        .map(|index| top_level_frame(index, &mut rng, &mut next_id))
        .collect();
    let mut doc = json!({
        "version": "0.8.5",
        "themes": { "Mode": ["Light", "Dark"] },
        "variables": {
            "--muted": { "type": "color", "value": [
                { "value": "#F1F5F9", "theme": { "Mode": "Light" } },
                { "value": "#334155", "theme": { "Mode": "Dark" } } ] },
            "--muted-foreground": { "type": "color", "value": [
                { "value": "#64748B", "theme": { "Mode": "Light" } },
                { "value": "#94A3B8", "theme": { "Mode": "Dark" } } ] },
        },
    });
    if shape.pages <= 1 {
        doc["children"] = Value::Array(frames);
    } else {
        let per_page = frames.len().div_ceil(shape.pages).max(1);
        let mut pages = Vec::new();
        let mut index = 0;
        while !frames.is_empty() {
            let take = per_page.min(frames.len());
            let children: Vec<Value> = frames.drain(..take).collect();
            pages.push(json!({
                "id": format!("page-{index}"),
                "name": format!("Page {index}"),
                "children": children,
            }));
            index += 1;
        }
        doc["pages"] = Value::Array(pages);
        doc["children"] = json!([]);
    }
    doc.to_string()
}

fn fresh_id(next_id: &mut u64) -> String {
    let id = format!("n{next_id}");
    *next_id += 1;
    id
}

fn top_level_frame(index: usize, rng: &mut Lcg, next_id: &mut u64) -> Value {
    let size = FRAME_SIZES[index % FRAME_SIZES.len()];
    let mut budget = size.saturating_sub(1);
    let column = (index % 8) as f64;
    let row = (index / 8) as f64;
    let mut children = Vec::new();
    if size >= 12 {
        // Real screens carry their own status bar; without one the write
        // repairs would insert 680 of them and the measurement would be about
        // that instead.
        children.push(status_bar(rng, next_id));
        budget = budget.saturating_sub(3);
    }
    if size >= 80 {
        children.push(deep_chain(DEEP_CHAIN, rng, next_id));
        budget = budget.saturating_sub(DEEP_CHAIN + 1);
    }
    fill_children(&mut children, &mut budget, 1, rng, next_id);
    json!({
        "type": "frame",
        "id": fresh_id(next_id),
        "name": format!("{index} Screen {}", index % 17),
        "x": column * 450.0,
        "y": row * 2600.0,
        "width": 390.0,
        "height": 2400.0,
        "layout": "vertical",
        "clipContent": true,
        "fill": [{ "type": "solid", "color": "#F6F1E7" }],
        "children": children,
    })
}

fn status_bar(rng: &mut Lcg, next_id: &mut u64) -> Value {
    json!({
        "type": "frame",
        "id": fresh_id(next_id),
        "name": "Status Bar",
        "role": "status-bar",
        "width": "fill_container",
        "height": 62.0,
        "layout": "none",
        "children": [
            { "type": "frame", "id": fresh_id(next_id), "name": "Time", "x": 34.0, "y": 21.0,
              "width": 54.0, "height": 22.0, "layout": "none",
              "children": [text_node(rng, next_id)] },
        ],
    })
}

/// `depth` frames nested in each other, with a text leaf at the bottom.
fn deep_chain(depth: usize, rng: &mut Lcg, next_id: &mut u64) -> Value {
    if depth == 0 {
        return text_node(rng, next_id);
    }
    json!({
        "type": "frame",
        "id": fresh_id(next_id),
        "name": format!("Wrapper {depth}"),
        "width": "fill_container",
        "height": "fit_content",
        "layout": if depth.is_multiple_of(2) { "horizontal" } else { "vertical" },
        "padding": 4.0,
        "gap": 4.0,
        "children": [deep_chain(depth - 1, rng, next_id)],
    })
}

/// Add leaves and small containers to `out` until `budget` nodes are spent.
fn fill_children(
    out: &mut Vec<Value>,
    budget: &mut usize,
    depth: usize,
    rng: &mut Lcg,
    next_id: &mut u64,
) {
    while *budget > 0 {
        let pick = rng.next(100);
        if pick < 22 && *budget >= 4 && depth < 6 {
            *budget -= 1;
            let mut inner_budget = (*budget).min(3 + rng.next(8) as usize);
            *budget -= inner_budget;
            let mut inner = Vec::new();
            fill_children(&mut inner, &mut inner_budget, depth + 1, rng, next_id);
            out.push(json!({
                "type": "frame",
                "id": fresh_id(next_id),
                "name": format!("Card {depth}"),
                "width": "fill_container",
                "height": "fit_content",
                "layout": if depth.is_multiple_of(2) { "horizontal" } else { "vertical" },
                "padding": 8.0,
                "gap": 6.0,
                "cornerRadius": 8.0,
                "fill": [{ "type": "solid", "color": "#FFFFFF" }],
                "children": inner,
            }));
            continue;
        }
        *budget -= 1;
        out.push(match pick {
            22..=71 => text_node(rng, next_id),
            72..=84 => json!({
                "type": "icon_font",
                "id": fresh_id(next_id),
                "iconFontName": ICON_NAMES[rng.next(5) as usize],
                "width": 20.0,
                "height": 20.0,
                "fill": [{ "type": "solid", "color": "#111111" }],
            }),
            85..=94 => json!({
                "type": "rectangle",
                "id": fresh_id(next_id),
                "name": "Divider",
                "width": "fill_container",
                "height": 1.0,
                "fill": [{ "type": "solid", "color": "#E2E8F0" }],
            }),
            _ => json!({
                "type": "path",
                "id": fresh_id(next_id),
                "name": "Glyph",
                "d": "M0 0L10 0L10 10L0 10z",
                "width": 12.0,
                "height": 12.0,
                "fill": [{ "type": "solid", "color": "#000000ff" }],
            }),
        });
    }
}

fn text_node(rng: &mut Lcg, next_id: &mut u64) -> Value {
    let muted = rng.next(4) == 0;
    json!({
        "type": "text",
        "id": fresh_id(next_id),
        "name": "Label",
        "content": format!("Label {}", rng.next(1000)),
        "fontFamily": "Inter",
        "fontSize": 14.0 + rng.next(6) as f64,
        "fontWeight": 500,
        "width": "fill_container",
        "height": "fit_content",
        "fill": [{ "type": "solid", "color": if muted { "$--muted-foreground" } else { "#1A1A1A" } }],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn count(value: &Value, depth: usize, deepest: &mut usize) -> usize {
        *deepest = (*deepest).max(depth);
        1 + value["children"].as_array().map_or(0, |kids| {
            kids.iter().map(|k| count(k, depth + 1, deepest)).sum()
        })
    }

    /// Invariant: the real-shape document is about the real one's size and
    /// nesting, and the generator is deterministic.
    #[test]
    fn real_shape_matches_the_owner_document_scale() {
        let source = synthetic_document_source(SynthShape::REAL);
        assert_eq!(source, synthetic_document_source(SynthShape::REAL));
        let doc: Value = serde_json::from_str(&source).expect("json");
        let mut deepest = 0;
        let nodes: usize = doc["children"]
            .as_array()
            .expect("children")
            .iter()
            .map(|frame| count(frame, 0, &mut deepest))
            .sum();
        assert!((25_000..45_000).contains(&nodes), "nodes {nodes}");
        assert!((10..=14).contains(&deepest), "depth {deepest}");
    }

    /// Invariant: `pages > 1` spreads the same frames over a pages array.
    #[test]
    fn multi_page_shape_keeps_every_frame() {
        let shape = SynthShape {
            frames: 52,
            pages: 26,
        };
        let doc: Value = serde_json::from_str(&synthetic_document_source(shape)).expect("json");
        let pages = doc["pages"].as_array().expect("pages");
        assert_eq!(pages.len(), 26);
        let frames: usize = pages
            .iter()
            .map(|page| page["children"].as_array().map_or(0, Vec::len))
            .sum();
        assert_eq!(frames, 52);
    }
}
