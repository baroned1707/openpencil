//! Scale checks: a synthetic 30k-node document, and (ignored) the owner's real
//! design file when a read-only copy is available.

use std::time::Instant;

use jian_ops_schema::PenDocument;
use serde_json::{json, Value};

use super::merge;
use super::test_support::*;

const PAGES: usize = 26;
const SECTIONS_PER_PAGE: usize = 23;
const TEXTS_PER_SECTION: usize = 49;

/// 26 pages x 23 sections x (1 frame + 49 texts) = 29,900 nodes.
fn big_document() -> PenDocument {
    let pages: Vec<Value> = (0..PAGES)
        .map(|p| {
            let sections: Vec<Value> = (0..SECTIONS_PER_PAGE)
                .map(|s| {
                    let texts: Vec<Value> = (0..TEXTS_PER_SECTION)
                        .map(|t| text(&format!("p{p}s{s}t{t}"), &format!("text {p}/{s}/{t}")))
                        .collect();
                    frame(&format!("p{p}s{s}"), texts)
                })
                .collect();
            page(&format!("page{p}"), sections)
        })
        .collect();
    parse(doc_of(pages))
}

#[test]
fn thirty_thousand_nodes_merge_quickly() {
    let base = big_document();
    let total = PAGES * SECTIONS_PER_PAGE * (1 + TEXTS_PER_SECTION);
    assert!(total >= 29_000, "{total}");

    let mine = edited(&base, |doc| {
        for p in 0..PAGES {
            for t in 0..8 {
                doc["pages"][p]["children"][1]["children"][t]["content"] = json!("mine");
            }
        }
        doc["pages"][3]["children"][2]["children"]
            .as_array_mut()
            .unwrap()
            .push(text("mine-new", "added by mine"));
    });
    let theirs = edited(&base, |doc| {
        for p in 0..PAGES {
            for t in 10..18 {
                doc["pages"][p]["children"][1]["children"][t]["content"] = json!("theirs");
            }
        }
        for p in 0..10 {
            doc["pages"][p]["children"]
                .as_array_mut()
                .unwrap()
                .push(frame(&format!("new{p}"), vec![]));
        }
        // A collision: both sides invent the same id.
        doc["pages"][3]["children"][2]["children"]
            .as_array_mut()
            .unwrap()
            .push(text("mine-new", "added by theirs"));
    });

    let started = Instant::now();
    let outcome = merge(base, mine, theirs).expect("merge succeeds");
    let elapsed = started.elapsed();
    println!("merged {total} nodes in {elapsed:?}: {:?}", outcome.report);

    assert_eq!(outcome.report.added_from_theirs, 10 + 1);
    assert_eq!(outcome.report.updated_from_theirs, PAGES * 8);
    assert_eq!(outcome.report.remapped_ids.len(), 1);
    assert_eq!(node(&outcome.merged, "p25s1t0").unwrap()["content"], "mine");
    assert_eq!(
        node(&outcome.merged, "p25s1t10").unwrap()["content"],
        "theirs"
    );
    assert!(
        elapsed.as_secs() < 20,
        "merge took {elapsed:?}; it must stay near-linear"
    );
}

/// Owner-run: needs the read-only copy of the real design.
/// `cargo test -p op-opmerge real_design -- --ignored --nocapture`
#[test]
#[ignore = "needs the 19.8 MB design copy in the scratchpad"]
fn real_design_copy_merges_a_small_edit_and_a_small_add() {
    const PATH: &str = "/private/tmp/claude-501/-Users-baroned-Documents-Workspace-personal-openpencil/560139e8-23f0-4962-a460-fa805f5537ee/scratchpad/bench/design-copy.op";
    let Ok(source) = std::fs::read_to_string(PATH) else {
        println!("design copy not found, skipping");
        return;
    };
    let started = Instant::now();
    let loaded = jian_ops_schema::load_str(&source).expect("design copy loads");
    let base = loaded.value;
    println!("parse: {:?}", started.elapsed());
    println!(
        "size_of PenNode = {}",
        std::mem::size_of::<jian_ops_schema::node::PenNode>()
    );
    println!("node count = {}", {
        let v = serde_json::to_value(&base).unwrap();
        fn count(v: &Value) -> usize {
            v.get("children")
                .and_then(Value::as_array)
                .map_or(0, |c| c.len() + c.iter().map(count).sum::<usize>())
        }
        count(&v)
    });

    let started = Instant::now();
    let probe = serde_json::to_value(&base).expect("serialize");
    println!(
        "to_value (for picking test targets): {:?}",
        started.elapsed()
    );
    let page = probe["pages"][0]["id"].as_str().map(str::to_owned);
    println!(
        "pages: {}, top-level children: {}",
        probe["pages"].as_array().map_or(0, Vec::len),
        probe["children"].as_array().map_or(0, Vec::len)
    );
    let text_id = first_text_id(&probe).expect("a text node");
    drop(probe);

    let started = Instant::now();
    let mut mine = base.clone();
    let mut theirs = base.clone();
    println!("two clones: {:?}", started.elapsed());
    set_text(&mut mine, &text_id, "edited by mine");
    add_text(
        &mut theirs,
        page.as_deref(),
        "merge-probe-theirs",
        "added by theirs",
    );

    let started = Instant::now();
    let outcome = merge(base, mine, theirs).expect("the real design merges");
    println!("merge: {:?}  {:?}", started.elapsed(), outcome.report);
    assert_eq!(outcome.report.added_from_theirs, 1);
    assert_eq!(outcome.report.kept_mine_on_conflict, 0);
}

fn first_text_id(value: &Value) -> Option<String> {
    if value.get("type").and_then(Value::as_str) == Some("text") {
        return value.get("id").and_then(Value::as_str).map(str::to_owned);
    }
    ["pages", "children"]
        .iter()
        .filter_map(|key| value.get(key).and_then(Value::as_array))
        .flatten()
        .find_map(first_text_id)
}

fn set_text(doc: &mut PenDocument, id: &str, content: &str) {
    use jian_ops_schema::node::{PenNode, TextContent};
    fn walk(nodes: &mut [PenNode], id: &str, content: &str) -> bool {
        for node in nodes {
            if let PenNode::Text(text) = node {
                if text.base.id == id {
                    text.content = TextContent::Plain(content.to_owned());
                    return true;
                }
            }
            let children: Option<&mut Vec<PenNode>> = match node {
                PenNode::Frame(n) => n.children.as_mut(),
                PenNode::Group(n) => n.children.as_mut(),
                PenNode::Rectangle(n) => n.children.as_mut(),
                PenNode::Tabs(n) => n.children.as_mut(),
                PenNode::Ref(n) => n.children.as_mut(),
                _ => None,
            };
            if let Some(children) = children {
                if walk(children, id, content) {
                    return true;
                }
            }
        }
        false
    }
    let mut pages = doc.pages.take().unwrap_or_default();
    let found = pages
        .iter_mut()
        .any(|page| walk(&mut page.children, id, content))
        || walk(&mut doc.children, id, content);
    doc.pages = Some(pages);
    assert!(found, "text node {id} exists");
}

fn add_text(doc: &mut PenDocument, page_id: Option<&str>, id: &str, content: &str) {
    let node: jian_ops_schema::node::PenNode =
        serde_json::from_value(text(id, content)).expect("text node");
    match page_id {
        Some(page_id) => {
            let pages = doc.pages.as_mut().expect("pages");
            let page = pages.iter_mut().find(|p| p.id == page_id).expect("page");
            page.children.push(node);
        }
        None => doc.children.push(node),
    }
}
