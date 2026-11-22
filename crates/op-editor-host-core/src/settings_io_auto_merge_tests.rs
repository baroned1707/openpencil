//! `auto_merge_external_changes`: defaults on, an explicit off survives a round
//! trip through the real settings file, and a file written before the field
//! existed keeps it on.

use super::super::*;

#[test]
fn auto_merge_setting_defaults_on_and_round_trips() {
    let mut state = EditorState::new();
    assert!(state.editor_ui.agent_settings.auto_merge_external_changes);
    assert_eq!(to_payload(&state).auto_merge_external_changes, Some(true));

    let before = fingerprint(&state);
    state.editor_ui.agent_settings.auto_merge_external_changes = false;
    assert!(before != fingerprint(&state), "a flip must trigger a save");

    let sequence = SETTINGS_TEMP_SEQUENCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!(
        "openpencil-settings-auto-merge-{}-{sequence}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let path = root.join("settings.json");
    save_checked_to_path(&state, &path).expect("atomic save");
    let written = std::fs::read_to_string(&path).unwrap();
    let raw: serde_json::Value = serde_json::from_str(&written).unwrap();
    assert_eq!(raw["auto_merge_external_changes"], false, "{written}");
    assert!(settings_io_checked::validate_payload_fields(&raw).is_ok());

    let mut restored = EditorState::new();
    assert!(load_lenient_from_path(&mut restored, &path));
    assert!(
        !restored
            .editor_ui
            .agent_settings
            .auto_merge_external_changes
    );

    let mut legacy = EditorState::new();
    let mut payload = to_payload(&legacy);
    payload.auto_merge_external_changes = None;
    apply_payload(&mut legacy, payload);
    assert!(legacy.editor_ui.agent_settings.auto_merge_external_changes);
    let _ = std::fs::remove_dir_all(root);
}
