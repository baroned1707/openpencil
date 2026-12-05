//! The "silently repaired" half of the MCP-only `schema` guideline topic is
//! checked against the real normalizer: every spelling the page says is
//! repaired must come out as the canonical form the page names, and the page
//! must name both spellings. Delete or change a repair and a case fails; claim
//! a repair that does not exist and a case fails. The node types, fields and
//! enum values are checked in `op-ai-skills` (`schema_topic_tests.rs`).

use serde_json::{json, Value};

use crate::batch_design::normalize_node_shape;
use crate::batch_design_normalize::normalize_replacement_node_shape;
use crate::batch_program_dialect::repair_node_dialect;

/// The text an external agent reads for `get_guidelines topic:"schema"`.
fn served_text() -> String {
    op_ai_skills::guideline_for_surface("schema", op_ai_skills::PromptSurface::Mcp)
        .expect("schema topic is served on the MCP surface")
}

struct Case {
    label: &'static str,
    input: Value,
    /// JSON pointer into the normalized node and the value it must hold.
    expect: Vec<(&'static str, Value)>,
    /// Strings the page must contain: the spelling you write and the one stored.
    page_names: Vec<&'static str>,
}

fn case(
    label: &'static str,
    input: Value,
    expect: Vec<(&'static str, Value)>,
    page_names: Vec<&'static str>,
) -> Case {
    Case {
        label,
        input,
        expect,
        page_names,
    }
}

fn cases() -> Vec<Case> {
    vec![
        case(
            "layoutMode and itemSpacing",
            json!({"type":"frame","id":"a","layoutMode":"row","itemSpacing":8}),
            vec![("/layout", json!("horizontal")), ("/gap", json!(8))],
            vec![
                "layoutMode",
                "itemSpacing",
                "`layout`",
                "`gap`",
                "horizontal",
            ],
        ),
        case(
            "direction column",
            json!({"type":"frame","id":"a","direction":"column"}),
            vec![("/layout", json!("vertical"))],
            vec!["direction", "column", "vertical"],
        ),
        case(
            "figma axis alignment",
            json!({"type":"frame","id":"a","primaryAxisAlignItems":"MIN","counterAxisAlignItems":"MAX"}),
            vec![
                ("/justifyContent", json!("start")),
                ("/alignItems", json!("end")),
            ],
            vec![
                "primaryAxisAlignItems",
                "counterAxisAlignItems",
                "MIN",
                "MAX",
            ],
        ),
        case(
            "structured layout object",
            json!({"type":"frame","id":"a","layout":{"type":"horizontal","gap":4,"padding":8}}),
            vec![
                ("/layout", json!("horizontal")),
                ("/gap", json!(4)),
                ("/padding", json!(8)),
            ],
            vec!["layout:{type,gap,padding}", "flat `layout` string"],
        ),
        case(
            "css flex names",
            json!({"type":"frame","id":"a","justifyContent":"space-between","alignItems":"flex-end"}),
            vec![
                ("/justifyContent", json!("space_between")),
                ("/alignItems", json!("end")),
            ],
            vec!["flex-start", "flex-end", "space-between", "space_between"],
        ),
        case(
            "space-evenly is lossy",
            json!({"type":"frame","id":"a","justifyContent":"space-evenly"}),
            vec![("/justifyContent", json!("space_between"))],
            vec!["space-evenly", "not the same layout"],
        ),
        case(
            "sizing spellings",
            json!({"type":"frame","id":"a","width":"fill-container","height":"hug"}),
            vec![
                ("/width", json!("fill_container")),
                ("/height", json!("fit_content")),
            ],
            vec!["fill-container", "hug", "fill_container", "fit_content"],
        ),
        case(
            "auto sizing is dropped",
            json!({"type":"frame","id":"a","width":"auto"}),
            vec![("/width", Value::Null)],
            vec!["`auto`", "key removed"],
        ),
        case(
            "fill string",
            json!({"type":"rectangle","id":"a","fill":"#ffffff"}),
            vec![
                ("/fill/0/type", json!("solid")),
                ("/fill/0/color", json!("#ffffff")),
            ],
            vec!["fill:\"#hex\"", "[{type:\"solid\",color}]"],
        ),
        case(
            "fill object",
            json!({"type":"rectangle","id":"a","fill":{"type":"solid","color":"#000"}}),
            vec![("/fill/0/color", json!("#000"))],
            vec!["or one object"],
        ),
        case(
            "gradient type and stop position",
            json!({"type":"rectangle","id":"a","fill":[{"type":"linear-gradient","angle":90,
                "stops":[{"pos":0,"color":"#000"},{"pos":1,"color":"#fff"}]}]}),
            vec![
                ("/fill/0/type", json!("linear_gradient")),
                ("/fill/0/stops/1/offset", json!(1)),
            ],
            vec!["linear-gradient", "linearGradient", "`pos`", "`offset`"],
        ),
        case(
            "image fill src and cover",
            json!({"type":"rectangle","id":"a","fill":[{"type":"image","src":"a.png","fit":"cover"}]}),
            vec![
                ("/fill/0/url", json!("a.png")),
                ("/fill/0/mode", json!("crop")),
            ],
            vec!["cover", "contain", "`url`", "`crop`"],
        ),
        case(
            "stroke colour string",
            json!({"type":"rectangle","id":"a","stroke":"#111"}),
            vec![
                ("/stroke/thickness", json!(1)),
                ("/stroke/fill/0/color", json!("#111")),
            ],
            vec!["stroke:\"#hex\"", "thickness:1"],
        ),
        case(
            "stroke color and width",
            json!({"type":"rectangle","id":"a","stroke":{"color":"#111","width":3}}),
            vec![
                ("/stroke/thickness", json!(3)),
                ("/stroke/fill/0/color", json!("#111")),
            ],
            vec!["stroke `color` `width`"],
        ),
        case(
            "stroke without thickness",
            json!({"type":"rectangle","id":"a","stroke":{"fill":[{"type":"solid","color":"#111"}]}}),
            vec![("/stroke/thickness", json!(1))],
            vec!["missing stroke `thickness`"],
        ),
        case(
            "strokeWeight on the node",
            json!({"type":"rectangle","id":"a","stroke":"#111","strokeWeight":2}),
            vec![("/stroke/thickness", json!(2))],
            vec!["strokeWeight"],
        ),
        case(
            "three value padding",
            json!({"type":"frame","id":"a","padding":[8,16,24]}),
            vec![("/padding", json!([8, 16, 24, 16]))],
            vec!["padding:[a,b,c]", "[a,b,c,b]"],
        ),
        case(
            "singular effect with a partial shadow",
            json!({"type":"frame","id":"a","effect":{"type":"shadow","offsetY":4}}),
            vec![
                ("/effects/0/type", json!("shadow")),
                ("/effects/0/spread", json!(0)),
                ("/effects/0/blur", json!(0)),
                ("/effects/0/color", json!("#00000040")),
            ],
            vec!["`effect`", "`effects`", "spread", "#00000040"],
        ),
        case(
            "image url alias",
            json!({"type":"image","id":"a","url":"https://x/y.png"}),
            vec![("/src", json!("https://x/y.png"))],
            vec!["image `url` or `source`", "`src`"],
        ),
        case(
            "image without src is an empty slot",
            json!({"type":"image","id":"a"}),
            vec![("/src", json!(""))],
            vec!["empty = placeholder slot"],
        ),
        case(
            "textGrowth borrowed from sizing",
            json!({"type":"text","id":"a","content":"x","textGrowth":"fit_content"}),
            vec![("/textGrowth", json!("auto"))],
            vec![
                "`textGrowth` `fit_content` `hug` `fixed`",
                "fixed-width-height",
            ],
        ),
        case(
            "textGrowth fixed",
            json!({"type":"text","id":"a","content":"x","textGrowth":"fixed"}),
            vec![("/textGrowth", json!("fixed-width-height"))],
            vec!["`fixed`"],
        ),
        case(
            "logical text alignment",
            json!({"type":"text","id":"a","content":"x","textAlign":"end"}),
            vec![("/textAlign", json!("right"))],
            vec!["`textAlign` `start` `end`", "`left` `right`"],
        ),
        case(
            "video alias",
            json!({"type":"video","id":"a","src":"clip.mp4","poster":"poster.png"}),
            vec![
                ("/type", json!("image")),
                ("/src", json!("poster.png")),
                ("/video/src", json!("clip.mp4")),
            ],
            vec!["type:\"video\"", "`poster`", "`video.src`"],
        ),
        case(
            "text bounds on insert and replace",
            json!({"type":"text","id":"a","content":"hello"}),
            vec![
                ("/width", json!("fit_content")),
                ("/height", json!("fit_content")),
            ],
            vec![
                "the `replace_node` tool leaves it",
                "`fit_content` for both",
            ],
        ),
    ]
}

/// Spellings the program-DSL dialect pass repairs (`I` / `R` bodies; the
/// field-level ones also run on `U` patches). Same contract as `cases()`.
fn dialect_cases() -> Vec<Case> {
    vec![
        case(
            "textAlignVertical center",
            json!({"type":"text","id":"a","content":"x","textAlignVertical":"center"}),
            vec![("/textAlignVertical", json!("middle"))],
            vec!["`textAlignVertical` `center`", "`middle`"],
        ),
        case(
            "cornerRadius object",
            json!({"type":"rectangle","id":"a","cornerRadius":{"topLeft":4,"bottomRight":8}}),
            vec![("/cornerRadius", json!([4.0, 0.0, 8.0, 0.0]))],
            vec!["`{topLeft,...}`", "`[tl,tr,br,bl]`"],
        ),
        case(
            "cornerRadius px string",
            json!({"type":"rectangle","id":"a","cornerRadius":"8px"}),
            vec![("/cornerRadius", json!(8.0))],
            vec!["`\"8px\"`"],
        ),
        case(
            "cornerRadius css pair",
            json!({"type":"rectangle","id":"a","cornerRadius":[4,8]}),
            vec![("/cornerRadius", json!([4.0, 8.0, 4.0, 8.0]))],
            vec!["`[a,b]`"],
        ),
        case(
            "leadingIcon object",
            json!({"type":"text_input","id":"a","leadingIcon":{"iconFontName":"search","width":16}}),
            vec![("/leadingIcon", json!("search"))],
            vec!["`leadingIcon` as an icon object", "glyph name"],
        ),
        case(
            "alias type",
            json!({"type":"badge","id":"a","content":"New"}),
            vec![
                ("/type", json!("frame")),
                ("/children/0/type", json!("text")),
            ],
            vec!["`badge`", "`frame` / `rectangle`"],
        ),
        case(
            "missing type inferred",
            json!({"id":"a","content":"hello"}),
            vec![("/type", json!("text"))],
            vec!["no `type`", "an inferred type"],
        ),
    ]
}

#[test]
fn every_dialect_repair_the_page_lists_is_done_by_the_program_dsl() {
    let page = served_text();
    for case in dialect_cases() {
        let mut node = case.input.clone();
        let mut notes = Vec::new();
        repair_node_dialect(&mut node, &mut notes);
        for (pointer, expected) in &case.expect {
            let actual = node.pointer(pointer).cloned().unwrap_or(Value::Null);
            assert_eq!(&actual, expected, "{}: {pointer} in {node}", case.label);
        }
        for name in &case.page_names {
            assert!(
                page.contains(name),
                "{}: the schema page does not contain {name:?}",
                case.label
            );
        }
    }
}

#[test]
fn every_repair_the_page_lists_is_done_by_the_normalizer() {
    let page = served_text();
    let cases = cases();
    assert!(cases.len() >= 22, "the repair cases were thinned out");
    for case in cases {
        let mut node = case.input.clone();
        normalize_node_shape(&mut node);
        for (pointer, expected) in &case.expect {
            let actual = node.pointer(pointer).cloned().unwrap_or(Value::Null);
            assert_eq!(&actual, expected, "{}: {pointer} in {node}", case.label);
        }
        for name in &case.page_names {
            assert!(
                page.contains(name),
                "{}: the schema page does not contain {name:?}",
                case.label
            );
        }
    }
}

#[test]
fn replacing_a_node_in_a_batch_adds_text_bounds_like_insert() {
    // `R` in batch_design goes through `parse_node_body`, the same path as `I`;
    // only the separate `replace_node` tool skips the text bounds.
    let raw = r#"{"type":"text","id":"a","content":"hello"}"#;
    let parsed = crate::batch_program_node_parse::parse_node_body(
        raw,
        crate::batch_program_node_parse::NodeParseOptions::default(),
    )
    .expect("a text node parses");
    let value = serde_json::to_value(&parsed.node).expect("serializable");
    assert_eq!(value["width"], json!("fit_content"));
    assert_eq!(value["height"], json!("fit_content"));
    let mut node = json!({"type":"text","id":"a","content":"hello"});
    normalize_replacement_node_shape(&mut node);
    assert!(node.get("width").is_none() && node.get("height").is_none());
    let page = served_text();
    assert!(page.contains("(`I` and `R`; the `replace_node` tool leaves it)"));
}

#[test]
fn what_the_page_says_is_not_repaired_is_left_alone() {
    // Quoted numbers and percentages stay strings: the page tells the agent to
    // write numbers.
    let mut node = json!({"type":"frame","id":"a","width":"100%","height":"158px"});
    normalize_node_shape(&mut node);
    assert_eq!(node["width"], json!("100%"));
    assert_eq!(node["height"], json!("158px"));
    // An effect type outside the known kinds is left exactly as authored.
    let mut node = json!({"type":"frame","id":"a","effects":[{"type":"sparkle"}]});
    normalize_node_shape(&mut node);
    assert_eq!(node["effects"][0]["type"], json!("sparkle"));
    let page = served_text();
    assert!(page
        .contains("`width`/`height` strings such as `\"100%\"` and `\"158px\"` are not converted"));
    assert!(page.contains("write the values listed above"));
}
