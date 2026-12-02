//! Characterization of the exact `snapshot_layout` wire output.
//!
//! The golden file records the tool's JSON (or error) for a matrix of
//! documents, flags and arguments. Perf work on the tool must keep it
//! byte-identical.

use std::collections::BTreeMap;

use jian_ops_schema::variable::{VariableKind, VariableScalar};
use op_editor_core::{EditorState, NodeId};

use crate::{snapshot_layout_snapshot, McpTool, ToolOutcome};

const GOLDEN: &str = include_str!("../tests/fixtures/snapshot_layout/golden.txt");

const MULTI_PAGE: &str = r##"{
  "version":"1.0.0",
  "pages":[
    {"id":"pg-a","name":"Home","children":[
      {"type":"frame","id":"a-root","name":"Root","x":10.5,"y":20,"width":300,"height":200,
       "children":[
         {"type":"frame","id":"a-stack","name":"Stack","x":5,"y":5,"width":200,"height":150,
          "layout":"vertical","gap":8,"padding":12,"children":[
            {"type":"text","id":"a-t1","name":"Title","width":120,"height":20,"content":"Hello"},
            {"type":"rectangle","id":"a-r1","width":100,"height":40},
            {"type":"frame","id":"a-inner","name":"Inner","width":80,"height":30,"children":[
              {"type":"rectangle","id":"a-deep","name":"Deep","x":3,"y":4.25,"width":10,"height":10}
            ]}
          ]},
         {"type":"rectangle","id":"a-r2","name":"Box","x":220,"y":10,"width":50.5,"height":60}
       ]},
      {"type":"rectangle","id":"a-lone","x":400,"y":0,"width":20,"height":20}
    ]},
    {"id":"pg-b","name":"Library","children":[
      {"type":"frame","id":"card","name":"Card","reusable":true,"x":600,"y":0,
       "width":100,"height":40,"children":[
         {"type":"rectangle","id":"card-bg","name":"Bg","x":0,"y":0,"width":100,"height":40}
       ]},
      {"type":"frame","id":"b-screen","name":"Screen","x":0,"y":0,"width":375,"height":600,
       "children":[
         {"type":"rectangle","id":"b-acc","name":"Accent","x":10,"y":10,"width":30,"height":20,
          "fill":[{"type":"solid","color":"#000000"}]},
         {"type":"text","id":"b-t","name":"Label","x":10,"y":50,"width":90,"height":18,
          "content":"Screen text"},
         {"type":"frame","id":"b-nest","name":"Nest","x":20,"y":100,"width":200,"height":100,
          "children":[{"type":"rectangle","id":"b-nest-r","x":4,"y":4,"width":20,"height":20}]}
       ]},
      {"type":"frame","id":"b-clip","name":"Clipper","x":500,"y":0,"width":100,"height":100,
       "clipContent":true,"layout":"none","children":[
         {"type":"rectangle","id":"b-fits","x":10,"y":10,"width":20,"height":20},
         {"type":"rectangle","id":"b-partial","x":80,"y":10,"width":50,"height":20},
         {"type":"rectangle","id":"b-outside","x":200,"y":10,"width":20,"height":20},
         {"type":"frame","id":"b-collapsed","x":10,"y":50,"width":0,"height":20}
       ]}
    ]},
    {"id":"pg-c","name":"Screens","children":[
      {"type":"frame","id":"c-screen","name":"Instances","x":0,"y":0,"width":400,"height":300,
       "children":[
         {"type":"ref","id":"c-inst","ref":"card","x":20,"y":30,"width":100,"height":40},
         {"type":"rectangle","id":"c-acc","name":"Accent2","x":150,"y":30,"width":30,"height":20,
          "fill":[{"type":"solid","color":"#000000"}]}
       ]}
    ]}
  ]
}"##;

const LEGACY: &str = r##"{
  "version":"1.0.0",
  "children":[
    {"type":"frame","id":"l-frame","name":"Frame","x":5,"y":6,"width":120,"height":80,
     "children":[{"type":"rectangle","id":"l-r","x":10,"y":10,"width":30,"height":30}]},
    {"type":"rectangle","id":"l-lone","x":200,"y":0,"width":10,"height":10}
  ]
}"##;

const EMPTY_PAGES_WITH_CHILDREN: &str = r##"{
  "version":"1.0.0","pages":[],
  "children":[{"type":"rectangle","id":"e-r","x":1,"y":2,"width":3,"height":4}]
}"##;

const EMPTY_DOC: &str = r##"{"version":"1.0.0","children":[]}"##;

const DUPLICATE_PAGE_IDS: &str = r##"{
  "version":"1.0.0",
  "pages":[
    {"id":"dup","name":"First","children":[
      {"type":"rectangle","id":"d1","x":1,"y":1,"width":10,"height":10}]},
    {"id":"dup","name":"Second","children":[
      {"type":"rectangle","id":"d2","x":2,"y":2,"width":20,"height":20}]}
  ]
}"##;

#[derive(Clone, Copy, Default)]
struct Variant {
    active_page: usize,
    workspace_visible: bool,
    preserve_geometry: bool,
    edited: bool,
    with_tokens: bool,
}

fn state(src: &str, variant: Variant) -> EditorState {
    let mut state = EditorState::from_document(
        jian_ops_schema::load_str(src)
            .expect("fixture parses")
            .value,
    );
    state.ui.active_page_index = variant.active_page;
    state.editor_ui.workspace.visible = variant.workspace_visible;
    state.editor_ui.preserve_authored_geometry = variant.preserve_geometry;
    if variant.with_tokens {
        state.create_variable(
            "brand",
            VariableKind::Color,
            VariableScalar::Str("#ff8800".into()),
        );
        for node in ["b-acc", "c-acc"] {
            state
                .ui
                .variables
                .fill_refs
                .insert(NodeId::new(node), "brand".into());
        }
    }
    if variant.edited {
        state.mark_document_changed();
    }
    state
}

fn call(state: &EditorState, args: &[(&str, &str)]) -> String {
    let args: BTreeMap<String, String> = args
        .iter()
        .map(|(key, value)| ((*key).to_string(), (*value).to_string()))
        .collect();
    match snapshot_layout_snapshot(state).call(&args) {
        ToolOutcome::OkJson(json) => format!("OK {json}"),
        ToolOutcome::Err(code, message) => format!("ERR {code:?} {message}"),
        other => panic!("unexpected outcome {other:?}"),
    }
}

/// Argument-driven cases against the three-page document at default flags.
fn argument_cases(out: &mut String) {
    let base = state(MULTI_PAGE, Variant::default());
    let mut record = |label: &str, state: &EditorState, args: &[(&str, &str)]| {
        out.push_str(&format!("## {label}\n{}\n", call(state, args)));
    };
    record("default", &base, &[]);
    for depth in ["0", "1", "2", "3", "99"] {
        record(&format!("maxDepth {depth}"), &base, &[("maxDepth", depth)]);
    }
    record("depth alias 2", &base, &[("depth", "2")]);
    for page in ["pg-a", "pg-b", "pg-c"] {
        record(
            &format!("pageId {page} maxDepth 99"),
            &base,
            &[("pageId", page), ("maxDepth", "99")],
        );
    }
    record("pageId pg-b default depth", &base, &[("pageId", "pg-b")]);
    record(
        "page_id alias pg-c",
        &base,
        &[("page_id", "pg-c"), ("maxDepth", "3")],
    );
    record(
        "page alias pg-b",
        &base,
        &[("page", "pg-b"), ("maxDepth", "3")],
    );
    record(
        "parentId a-root depth 1",
        &base,
        &[("parentId", "a-root"), ("maxDepth", "1")],
    );
    record(
        "parentId a-stack depth 3",
        &base,
        &[("parentId", "a-stack"), ("maxDepth", "3")],
    );
    record(
        "parent_id alias a-stack",
        &base,
        &[("parent_id", "a-stack")],
    );
    record(
        "parent alias a-inner depth 5",
        &base,
        &[("parent", "a-inner"), ("maxDepth", "5")],
    );
    record(
        "parentId leaf",
        &base,
        &[("parentId", "a-deep"), ("maxDepth", "3")],
    );
    record(
        "parentId on another page, no pageId",
        &base,
        &[("parentId", "b-screen")],
    );
    record(
        "parentId on another page, with its pageId",
        &base,
        &[
            ("parentId", "b-screen"),
            ("pageId", "pg-b"),
            ("maxDepth", "3"),
        ],
    );
    record("unknown pageId", &base, &[("pageId", "nope")]);
    record(
        "unknown pageId and bad maxDepth",
        &base,
        &[("pageId", "nope"), ("maxDepth", "x")],
    );
    record("bad maxDepth", &base, &[("maxDepth", "x")]);
    record("negative maxDepth", &base, &[("maxDepth", "-1")]);
    record(
        "bad maxDepth and unknown parentId",
        &base,
        &[("maxDepth", "x"), ("parentId", "nope")],
    );
    record("unknown parentId", &base, &[("parentId", "nope")]);
    record(
        "pageId pg-b with a parentId from pg-a",
        &base,
        &[("pageId", "pg-b"), ("parentId", "a-root")],
    );
    for active in [1, 2, 7] {
        let on_page = state(
            MULTI_PAGE,
            Variant {
                active_page: active,
                ..Variant::default()
            },
        );
        record(
            &format!("active page index {active} default"),
            &on_page,
            &[("maxDepth", "3")],
        );
    }
}

/// Every page of the three-page document under each editor flag combination.
fn flag_cases(out: &mut String) {
    let variants = [
        ("plain", Variant::default()),
        (
            "workspace visible",
            Variant {
                workspace_visible: true,
                ..Variant::default()
            },
        ),
        (
            "preserve geometry",
            Variant {
                preserve_geometry: true,
                ..Variant::default()
            },
        ),
        (
            "tokens",
            Variant {
                with_tokens: true,
                ..Variant::default()
            },
        ),
        (
            "edited",
            Variant {
                edited: true,
                ..Variant::default()
            },
        ),
        (
            "workspace visible, tokens, edited",
            Variant {
                workspace_visible: true,
                with_tokens: true,
                edited: true,
                ..Variant::default()
            },
        ),
        (
            "preserve geometry, tokens, edited",
            Variant {
                preserve_geometry: true,
                with_tokens: true,
                edited: true,
                ..Variant::default()
            },
        ),
    ];
    for (label, variant) in variants {
        let variant_state = state(
            MULTI_PAGE,
            Variant {
                active_page: 2,
                ..variant
            },
        );
        for page in ["pg-a", "pg-b", "pg-c"] {
            out.push_str(&format!(
                "## {label}: pageId {page}\n{}\n",
                call(&variant_state, &[("pageId", page), ("maxDepth", "99")])
            ));
        }
        out.push_str(&format!(
            "## {label}: active page\n{}\n",
            call(&variant_state, &[("maxDepth", "99")])
        ));
    }
}

/// Documents without `pages`, with an empty `pages`, empty, or duplicate ids.
fn shape_cases(out: &mut String) {
    let mut record = |label: &str, state: &EditorState, args: &[(&str, &str)]| {
        out.push_str(&format!("## {label}\n{}\n", call(state, args)));
    };
    for (label, variant) in [
        ("legacy", Variant::default()),
        (
            "legacy workspace visible",
            Variant {
                workspace_visible: true,
                ..Variant::default()
            },
        ),
        (
            "legacy preserve geometry",
            Variant {
                preserve_geometry: true,
                ..Variant::default()
            },
        ),
    ] {
        let legacy = state(LEGACY, variant);
        record(&format!("{label}: default"), &legacy, &[]);
        record(
            &format!("{label}: depth 99"),
            &legacy,
            &[("maxDepth", "99")],
        );
        record(
            &format!("{label}: pageId 0"),
            &legacy,
            &[("pageId", "0"), ("maxDepth", "99")],
        );
        record(
            &format!("{label}: pageId page-1"),
            &legacy,
            &[("pageId", "page-1")],
        );
        record(
            &format!("{label}: parentId"),
            &legacy,
            &[("parentId", "l-frame"), ("maxDepth", "2")],
        );
    }
    let empty_pages = state(EMPTY_PAGES_WITH_CHILDREN, Variant::default());
    record("empty pages array: default", &empty_pages, &[]);
    record(
        "empty pages array: pageId 0",
        &empty_pages,
        &[("pageId", "0")],
    );
    record(
        "empty doc: default",
        &state(EMPTY_DOC, Variant::default()),
        &[],
    );
    let duplicates = state(
        DUPLICATE_PAGE_IDS,
        Variant {
            active_page: 1,
            ..Variant::default()
        },
    );
    record(
        "duplicate page ids: active",
        &duplicates,
        &[("maxDepth", "9")],
    );
    record(
        "duplicate page ids: pageId dup",
        &duplicates,
        &[("pageId", "dup"), ("maxDepth", "9")],
    );
}

fn render_all() -> String {
    let mut out = String::new();
    argument_cases(&mut out);
    flag_cases(&mut out);
    shape_cases(&mut out);
    out
}

#[test]
fn snapshot_layout_output_matches_golden() {
    assert_eq!(render_all(), GOLDEN, "snapshot_layout wire output changed");
}
