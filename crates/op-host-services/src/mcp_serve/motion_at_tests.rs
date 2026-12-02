//! `atMs` on `get_screenshot` and `export_nodes`: the sampled frame follows
//! the declared motion, a call without `atMs` is unchanged, bad values are
//! refused, and the lean `get_screenshot` honours it.

use base64::Engine as _;
use op_editor_core::EditorState;
use serde_json::{json, Value};

use super::super::process_message_with_applier_profiled;
use super::super::screenshot_tool::get_screenshot_snapshot;
use super::super::tool_profile::McpAccessProfile;
use super::*;

/// A white 200x200 page holding a black 100x100 square (at 20,20) that fades
/// in over 100 ms (linear) on mount, and a second, still frame at x=300.
fn fixture() -> EditorState {
    let document = json!({
        "version": "1.1", "formatVersion": "1.1",
        "children": [
            {"type": "frame", "id": "page", "x": 0, "y": 0, "width": 200, "height": 200,
             "fill": [{"type": "solid", "color": "#ffffff"}],
             "children": [
                {"type": "rectangle", "id": "hero", "x": 20, "y": 20, "width": 100, "height": 100,
                 "opacity": 1, "fill": [{"type": "solid", "color": "#000000"}],
                 "animations": [{"trigger": "mount", "durationMs": 100, "easing": "linear",
                    "keyframes": [
                        {"offset": 0, "values": {"opacity": 0}},
                        {"offset": 1, "values": {"opacity": 1}}]}]}
             ]},
            {"type": "frame", "id": "other", "x": 300, "y": 0, "width": 80, "height": 80,
             "fill": [{"type": "solid", "color": "#ff0000"}]}
        ]
    });
    let loaded = jian_ops_schema::load_str(&document.to_string()).expect("fixture document");
    EditorState::from_document(loaded.value)
}

fn call(
    profile: McpAccessProfile,
    state: &mut EditorState,
    tool: &str,
    arguments: Value,
) -> String {
    let line = json!({
        "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": tool, "arguments": arguments},
    })
    .to_string();
    process_message_with_applier_profiled(state, &line, profile, |_, _, _| false)
        .expect("dispatch")
        .expect("response")
}

fn full(state: &mut EditorState, tool: &str, arguments: Value) -> String {
    call(McpAccessProfile::UNRESTRICTED, state, tool, arguments)
}

fn is_error(response: &str) -> bool {
    response.contains(r#""isError":true"#)
}

/// Base64 of the inline image block of a `get_screenshot` response.
fn inline_image(response: &str) -> String {
    let value: Value = serde_json::from_str(response).expect("response JSON");
    value["result"]["content"]
        .as_array()
        .and_then(|blocks| blocks.iter().find(|block| block["type"] == "image"))
        .and_then(|block| block["data"].as_str())
        .unwrap_or_else(|| panic!("no image block in {response}"))
        .to_string()
}

/// Base64 of the first file of an `export_nodes` response.
fn exported_file(response: &str) -> String {
    let value: Value = serde_json::from_str(&super::super::tool_text(response))
        .unwrap_or_else(|error| panic!("export JSON ({error}): {response}"));
    value["files"][0]["bytes_base64"]
        .as_str()
        .unwrap_or_else(|| panic!("no exported bytes in {response}"))
        .to_string()
}

/// Red channel at the middle of the animated square (document 70,70).
fn hero_red(image_base64: &str) -> u8 {
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(image_base64)
        .expect("base64");
    let image =
        skia_safe::Image::from_encoded(skia_safe::Data::new_copy(&bytes)).expect("decode PNG");
    let info = skia_safe::ImageInfo::new(
        (image.width(), image.height()),
        skia_safe::ColorType::RGBA8888,
        skia_safe::AlphaType::Unpremul,
        None,
    );
    let stride = image.width() as usize * 4;
    let mut pixels = vec![0u8; stride * image.height() as usize];
    assert!(image.read_pixels(
        &info,
        pixels.as_mut_slice(),
        stride,
        (0, 0),
        skia_safe::image::CachingHint::Allow
    ));
    // The page frame is 200 px wide; the image may be scaled, so index by ratio.
    let x = (70.0 / 200.0 * image.width() as f32) as usize;
    let y = (70.0 / 200.0 * image.height() as f32) as usize;
    pixels[y * stride + x * 4]
}

fn screenshot_at(state: &mut EditorState, at_ms: Value) -> String {
    inline_image(&full(
        state,
        "get_screenshot",
        json!({"nodeId": "page", "atMs": at_ms}),
    ))
}

#[test]
fn the_screenshot_follows_the_declared_motion() {
    let mut state = fixture();
    let (start, middle, end) = (
        screenshot_at(&mut state, json!(0)),
        screenshot_at(&mut state, json!(50)),
        screenshot_at(&mut state, json!(100)),
    );
    assert!(start != middle && middle != end && start != end);
    // Opacity 0 shows the white page, 1 the black square, 0.5 a mid grey.
    assert_eq!(hero_red(&start), 255, "start");
    assert_eq!(hero_red(&end), 0, "end");
    let grey = hero_red(&middle);
    assert!((100..=156).contains(&grey), "middle {grey}");
}

#[test]
fn a_call_without_at_ms_is_the_unchanged_static_frame() {
    let mut state = fixture();
    let response = full(&mut state, "get_screenshot", json!({"nodeId": "page"}));
    // The pre-change code path: the tool built straight over the static scene.
    let mut args = BTreeMap::new();
    args.insert("nodeId".to_string(), "page".to_string());
    let ToolOutcome::OkImageContent { image_base64, .. } =
        get_screenshot_snapshot(&state).call(&args)
    else {
        panic!("static screenshot");
    };
    assert_eq!(inline_image(&response), image_base64);
    // Nothing was sampled: the authored opacity 1 is not the frame at 0 ms.
    assert_ne!(inline_image(&response), screenshot_at(&mut state, json!(0)));
    // A blank value means absent.
    let blank = full(
        &mut state,
        "get_screenshot",
        json!({"nodeId": "page", "atMs": ""}),
    );
    assert_eq!(inline_image(&blank), image_base64);
}

#[test]
fn a_still_design_looks_the_same_at_any_time() {
    let mut state = fixture();
    let still = full(&mut state, "get_screenshot", json!({"nodeId": "other"}));
    for at_ms in [0, 50, 600_000] {
        let sampled = full(
            &mut state,
            "get_screenshot",
            json!({"nodeId": "other", "atMs": at_ms}),
        );
        assert!(!is_error(&sampled), "{sampled}");
        assert_eq!(inline_image(&sampled), inline_image(&still), "atMs {at_ms}");
    }
}

#[test]
fn export_nodes_follows_the_declared_motion() {
    let mut state = fixture();
    let export = |state: &mut EditorState, at_ms: Option<u64>| {
        let mut arguments = json!({"nodeIds": ["page"], "format": "png"});
        if let Some(at_ms) = at_ms {
            arguments["atMs"] = json!(at_ms);
        }
        let response = full(state, "export_nodes", arguments);
        assert!(!is_error(&response), "{response}");
        exported_file(&response)
    };
    let (start, end) = (export(&mut state, Some(0)), export(&mut state, Some(100)));
    assert_eq!(hero_red(&start), 255);
    assert_eq!(hero_red(&end), 0);
    assert_ne!(start, export(&mut state, Some(50)));
    assert_eq!(
        export(&mut state, None),
        end,
        "static is the authored frame"
    );
}

#[test]
fn bad_values_are_invalid_arguments_and_the_limit_is_accepted() {
    let mut state = fixture();
    for tool_arguments in [
        ("get_screenshot", json!({"nodeId": "page"})),
        (
            "export_nodes",
            json!({"nodeIds": ["page"], "format": "png"}),
        ),
    ] {
        let (tool, base) = tool_arguments;
        for bad in [
            json!(-1),
            json!("abc"),
            json!(1.5),
            json!(600_001),
            json!("+5"),
            json!("1e2"),
        ] {
            let mut arguments = base.clone();
            arguments["atMs"] = bad.clone();
            let response = full(&mut state, tool, arguments);
            assert!(is_error(&response), "{tool} {bad}: {response}");
            let text = super::super::tool_text(&response);
            assert!(text.contains("InvalidArgument"), "{tool} {bad}: {text}");
            assert!(text.contains("atMs"), "{tool} {bad}: {text}");
        }
        let mut arguments = base.clone();
        arguments["atMs"] = json!(600_000);
        let response = full(&mut state, tool, arguments);
        assert!(!is_error(&response), "{tool}: {response}");
    }
}

#[test]
fn parse_accepts_whole_milliseconds_only() {
    let args = |value: &str| BTreeMap::from([("atMs".to_string(), value.to_string())]);
    assert_eq!(parse_at_ms(&BTreeMap::new()), Ok(None));
    assert_eq!(parse_at_ms(&args("  ")), Ok(None));
    assert_eq!(parse_at_ms(&args("0")), Ok(Some(0)));
    assert_eq!(parse_at_ms(&args(" 250 ")), Ok(Some(250)));
    assert_eq!(parse_at_ms(&args("600000")), Ok(Some(600_000)));
    for bad in [
        "600001",
        "-1",
        "1.5",
        "abc",
        "+5",
        "99999999999999999999999",
    ] {
        assert!(parse_at_ms(&args(bad)).is_err(), "{bad}");
    }
}

#[test]
fn reduced_motion_shows_the_stable_state() {
    let mut state = fixture();
    state.editor_ui.reduced_motion = true;
    assert_eq!(hero_red(&screenshot_at(&mut state, json!(0))), 0);
}

#[test]
fn the_lean_screenshot_forwards_at_ms_to_both_of_its_paths() {
    let mut state = fixture();
    let lean = |state: &mut EditorState, arguments: Value| {
        let response = call(McpAccessProfile::LEAN, state, "get_screenshot", arguments);
        assert!(!is_error(&response), "{response}");
        response
    };
    // Inline image.
    let start = inline_image(&lean(&mut state, json!({"nodeId": "page", "atMs": 0})));
    let end = inline_image(&lean(&mut state, json!({"nodeId": "page", "atMs": 100})));
    assert_eq!((hero_red(&start), hero_red(&end)), (255, 0));
    // Export by format.
    let export = |state: &mut EditorState, at_ms: Value| {
        exported_file(&lean(
            state,
            json!({"nodeId": "page", "format": "png", "atMs": at_ms}),
        ))
    };
    assert_eq!(hero_red(&export(&mut state, json!(0))), 255);
    assert_eq!(hero_red(&export(&mut state, json!(100))), 0);
    // A bad value is refused on the lean path too.
    let refused = call(
        McpAccessProfile::LEAN,
        &mut state,
        "get_screenshot",
        json!({"nodeId": "page", "atMs": -3}),
    );
    assert!(is_error(&refused), "{refused}");
    assert!(super::super::tool_text(&refused).contains("InvalidArgument"));
}

#[test]
fn a_registry_that_cannot_sample_refuses_at_ms_instead_of_ignoring_it() {
    let state = fixture();
    let tool = StaticOnly(get_screenshot_snapshot(&state));
    let mut args = BTreeMap::from([("nodeId".to_string(), "page".to_string())]);
    assert!(matches!(
        tool.call(&args),
        ToolOutcome::OkImageContent { .. }
    ));
    args.insert("atMs".to_string(), "50".to_string());
    assert!(matches!(
        tool.call(&args),
        ToolOutcome::Err(ToolErrorCode::InvalidArgument, _)
    ));
}
