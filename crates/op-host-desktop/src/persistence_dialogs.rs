//! Window-title refresh and the native error dialog shared by Open / Save /
//! Export. Split out of `persistence.rs` (800-line ceiling); the spine
//! re-exports everything so call sites are unchanged.

use op_host_native::WidgetHostNative;
use op_host_services::doc_io::ErrorKind;
use std::path::PathBuf;

pub(crate) fn refresh_title(
    current_path: &Option<PathBuf>,
    window: Option<&winit::window::Window>,
) {
    let Some(window) = window else { return };
    let title = match current_path.as_ref().and_then(|p| p.file_name()) {
        Some(name) => format!(
            "{} — {}",
            name.to_string_lossy(),
            op_editor_ui::PRODUCT_NAME
        ),
        None => op_editor_ui::PRODUCT_NAME.to_string(),
    };
    window.set_title(&title);
}

/// Pop a native error dialog. Used by Open / Save / Export when the
/// underlying IO or parse step fails.
pub(super) fn show_error_dialog(
    host: &WidgetHostNative,
    kind: ErrorKind,
    path: Option<&std::path::Path>,
    detail: &str,
) {
    let locale = host.editor_state().editor_ui.locale;
    let (title_key, lead_key) = match kind {
        ErrorKind::Open => ("dialog.openErrorTitle", "dialog.openErrorLead"),
        ErrorKind::Save => ("dialog.saveErrorTitle", "dialog.saveErrorLead"),
        ErrorKind::Export => ("dialog.exportErrorTitle", "dialog.exportErrorLead"),
    };
    let mut body = op_i18n::translate(locale, lead_key).to_string();
    if let Some(p) = path {
        body.push_str("\n\n");
        body.push_str(&p.display().to_string());
    }
    body.push_str("\n\n");
    body.push_str(detail);
    crate::message_dialog::alert(
        op_i18n::translate(locale, title_key),
        &body,
        rfd::MessageLevel::Error,
    );
}

/// Public re-export of the native error dialog — used by the
/// background Figma import session (`figma_import_session::pump`) to
/// pop the same OS dialog the synchronous error path uses.
pub fn show_error_dialog_public(
    host: &WidgetHostNative,
    kind: ErrorKind,
    path: Option<&std::path::Path>,
    detail: &str,
) {
    show_error_dialog(host, kind, path, detail)
}
