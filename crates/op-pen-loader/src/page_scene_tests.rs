//! `editor_state_to_page_layout_scene` must reproduce one page of the full
//! scene exactly while leaving every other page unbuilt.

use crate::{editor_state_to_layout_scene, editor_state_to_page_layout_scene};
use jian_ops_schema::variable::{VariableKind, VariableScalar};
use op_editor_core::{EditorState, NodeId};

const THREE_PAGES: &str = r##"{
  "version":"1.0.0",
  "pages":[
    {"id":"home","name":"Home","children":[
      {"type":"frame","id":"stack","name":"Stack","x":5,"y":5,"width":200,"height":150,
       "layout":"vertical","gap":8,"padding":12,"children":[
         {"type":"text","id":"title","width":120,"height":20,"content":"Hello"},
         {"type":"rectangle","id":"box","width":100,"height":40}
       ]},
      {"type":"rectangle","id":"lone","x":400,"y":0,"width":20,"height":20}
    ]},
    {"id":"library","name":"Library","children":[
      {"type":"frame","id":"card","name":"Card","reusable":true,"x":0,"y":0,
       "width":100,"height":40,"children":[
         {"type":"rectangle","id":"card-bg","x":0,"y":0,"width":100,"height":40}
       ]},
      {"type":"rectangle","id":"accent","x":10,"y":60,"width":30,"height":20,
       "fill":[{"type":"solid","color":"#000000"}]}
    ]},
    {"id":"screen","name":"Screen","children":[
      {"type":"frame","id":"phone","x":0,"y":0,"width":375,"height":800,"children":[
        {"type":"ref","id":"instance","ref":"card","x":20,"y":30,"width":100,"height":40}
      ]}
    ]}
  ]
}"##;

const LEGACY: &str = r##"{
  "version":"1.0.0",
  "children":[
    {"type":"frame","id":"frame","x":5,"y":6,"width":120,"height":80,
     "children":[{"type":"rectangle","id":"inner","x":10,"y":10,"width":30,"height":30}]}
  ]
}"##;

fn state_from(src: &str) -> EditorState {
    EditorState::from_document(
        jian_ops_schema::load_str(src)
            .expect("fixture parses")
            .value,
    )
}

fn assert_page_matches_full(state: &EditorState, label: &str) {
    let full = editor_state_to_layout_scene(state);
    for index in 0..full.pages.len() {
        let single = editor_state_to_page_layout_scene(state, index);
        assert_eq!(single.pages.len(), full.pages.len(), "{label} page {index}");
        assert_eq!(single.active_page_index, index, "{label} page {index}");
        assert_eq!(
            single.pages[index], full.pages[index],
            "{label} page {index}"
        );
        for (other, page) in single.pages.iter().enumerate() {
            assert_eq!(page.id, full.pages[other].id, "{label} page {index}");
            assert_eq!(page.name, full.pages[other].name, "{label} page {index}");
            if other != index {
                assert!(
                    page.children.is_empty(),
                    "{label}: page {other} must stay unbuilt when answering page {index}"
                );
            }
        }
    }
}

#[test]
fn page_scene_matches_full_scene_for_every_flag_combination() {
    for workspace_visible in [false, true] {
        for preserve_geometry in [false, true] {
            for edited in [false, true] {
                for with_tokens in [false, true] {
                    let mut state = state_from(THREE_PAGES);
                    state.editor_ui.workspace.visible = workspace_visible;
                    state.editor_ui.preserve_authored_geometry = preserve_geometry;
                    if with_tokens {
                        state.create_variable(
                            "brand",
                            VariableKind::Color,
                            VariableScalar::Str("#ff8800".into()),
                        );
                        state
                            .ui
                            .variables
                            .fill_refs
                            .insert(NodeId::new("accent"), "brand".into());
                    }
                    if edited {
                        state.mark_document_changed();
                    }
                    for active in [0, 2] {
                        state.ui.active_page_index = active;
                        assert_page_matches_full(
                            &state,
                            &format!(
                                "workspace={workspace_visible} preserve={preserve_geometry} \
                                 edited={edited} tokens={with_tokens} active={active}"
                            ),
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn page_scene_resolves_refs_to_masters_on_other_pages() {
    let state = state_from(THREE_PAGES);
    let scene = editor_state_to_page_layout_scene(&state, 2);
    let instance = scene.pages[2].find("instance").expect("instance expands");
    assert_eq!(instance.children.len(), 1);
    assert!(scene.pages[0].children.is_empty());
    assert!(scene.pages[1].children.is_empty());
}

#[test]
fn page_scene_clamps_an_out_of_range_index_to_the_last_page() {
    let state = state_from(THREE_PAGES);
    let scene = editor_state_to_page_layout_scene(&state, 99);
    assert_eq!(scene.active_page_index, 2);
    assert!(scene.pages[2].find("phone").is_some());
}

#[test]
fn page_scene_of_a_page_less_document_matches_the_full_scene() {
    for workspace_visible in [false, true] {
        let mut state = state_from(LEGACY);
        state.editor_ui.workspace.visible = workspace_visible;
        assert_page_matches_full(&state, "legacy");
        let scene = editor_state_to_page_layout_scene(&state, 5);
        assert_eq!(scene.pages.len(), 1);
        assert!(scene.pages[0].find("inner").is_some());
    }
}

#[test]
fn page_scene_of_a_document_with_an_empty_pages_array_has_no_pages() {
    let state = state_from(r#"{"version":"1.0.0","pages":[],"children":[]}"#);
    assert_eq!(
        editor_state_to_page_layout_scene(&state, 0).pages.len(),
        editor_state_to_layout_scene(&state).pages.len()
    );
}
