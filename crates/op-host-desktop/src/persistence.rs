//! Desktop `.pen` / `.op` Save and Open dialog flow.
//!
//! Owns native pickers, [`run_action`] routing, and error dialogs.

use std::path::PathBuf;

use op_editor_core::EditorState;
use op_host_native::WidgetHostNative;
#[cfg(test)]
use op_host_services::doc_io::active_page_bbox;
use op_host_services::doc_io::{
    load_editor_state_with_report, load_initializing_empty_op_file, preserve_app_preferences,
    save_to_path, set_file_name_display, ActionOutcome, DocIoError, EmptyFileOutcome, ErrorKind,
    OpenedEditorState,
};

use crate::persistence_error::DocumentOpenError;

/// Document extensions for the native file-dialog filter (`.op` is the
/// canonical format, `.pen` the legacy alias). Order is cosmetic — save
/// dialogs always seed an explicit `.op` file name.
pub(crate) const DOCUMENT_EXTENSIONS: &[&str] = &["op", "pen"];

/// Pop a Save dialog (rfd native) and write a standalone document to the
/// chosen path. `Ok(Some(path))` on success, `Ok(None)` on user cancel, `Err`
/// on IO / encode failure.
///
/// Reports `doc_io::DocIoError` — the serializer's own reason — rather than
/// wrapping it: cancellation is already modelled by `Ok(None)`, so the only
/// thing that can fail here is the write, and a one-variant wrapper would add
/// no distinction. (Open is different and does get a wrapper; see
/// [`crate::persistence_error::DocumentOpenError`].)
fn save_as_dialog(state: &EditorState) -> Result<Option<PathBuf>, DocIoError> {
    let Some(path) = pick_save_as_path(state) else {
        return Ok(None);
    };
    save_to_path(state, &path)?;
    Ok(Some(path))
}

/// Pop only the native Save-As picker. Every ordinary desktop and close/reload
/// path uses this before handing serialization to [`crate::save_session`].
/// [`save_as_dialog`] remains only as the standalone synchronous residual.
pub fn pick_save_as_path(state: &EditorState) -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_title(op_i18n::translate(
            state.editor_ui.locale,
            "dialog.pickerSaveTitle",
        ))
        .add_filter(op_editor_ui::PRODUCT_NAME, DOCUMENT_EXTENSIONS)
        .set_file_name(format!(
            "{}.op",
            op_editor_core::export_name::document_export_stem(state)
        ))
        .save_file()
}

/// The Save As picker for a copy of a file that changed on disk: opens in the
/// original's folder with `default` (a name nothing uses) pre-filled.
#[cfg_attr(test, allow(dead_code))] // only the native conflict UI asks, tests inject
pub(crate) fn pick_save_copy_path(
    state: &EditorState,
    default: &std::path::Path,
) -> Option<PathBuf> {
    let mut dialog = rfd::FileDialog::new()
        .set_title(op_i18n::translate(
            state.editor_ui.locale,
            "dialog.pickerSaveTitle",
        ))
        .add_filter(op_editor_ui::PRODUCT_NAME, DOCUMENT_EXTENSIONS);
    if let Some(directory) = default.parent().filter(|dir| !dir.as_os_str().is_empty()) {
        dialog = dialog.set_directory(directory);
    }
    if let Some(name) = default.file_name() {
        dialog = dialog.set_file_name(name.to_string_lossy());
    }
    dialog.save_file()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use = "a Save As outcome may require scheduling a collaboration fork"]
pub(crate) enum SaveActionOutcome {
    Saved,
    Cancelled,
    Failed,
    Rejected,
    BackgroundForkRequired,
}

impl SaveActionOutcome {
    fn into_action_outcome(self) -> ActionOutcome {
        match self {
            Self::Saved => ActionOutcome::Saved,
            Self::BackgroundForkRequired => ActionOutcome::SaveAsForkRequired,
            Self::Cancelled | Self::Failed | Self::Rejected => ActionOutcome::Noop,
        }
    }
}

/// Cmd+S — save to `current_path` if known, else fall through to Save As.
/// Collaboration-bound Save As returns an explicit background-fork request;
/// this synchronous residual never detaches a session identity.
pub fn handle_save(
    host: &mut WidgetHostNative,
    current_path: &mut Option<PathBuf>,
    window: Option<&winit::window::Window>,
) -> SaveActionOutcome {
    let action = if current_path.is_some() {
        op_editor_core::CollabGateAction::SaveShared
    } else {
        op_editor_core::CollabGateAction::SaveFork
    };
    if !host.gate_collaboration_action(action, op_editor_core::CollabEditSource::User) {
        return SaveActionOutcome::Rejected;
    }
    if let Some(path) = current_path.clone() {
        match save_to_path(host.editor_state(), &path) {
            Err(e) => {
                eprintln!("[save] {e}");
                show_error_dialog(host, ErrorKind::Save, Some(&path), &e.to_string());
                return SaveActionOutcome::Failed;
            }
            Ok(()) => {
                crate::settings_io::touch_recent(host, &path);
                set_display_name(host, Some(&path));
                host.editor_state_mut().mark_saved_revision();
                return SaveActionOutcome::Saved;
            }
        }
    }
    handle_save_as(host, current_path, window)
}

fn set_display_name(host: &mut WidgetHostNative, path: Option<&std::path::Path>) {
    set_file_name_display(host.editor_state_mut(), path);
}

fn viewport_size_for_window(window: Option<&winit::window::Window>) -> (f32, f32) {
    window
        .map(|w| {
            let size = w.inner_size();
            let scale = w.scale_factor() as f32;
            (size.width as f32 / scale, size.height as f32 / scale)
        })
        .unwrap_or((super::INITIAL_VIEWPORT_W, super::INITIAL_VIEWPORT_H))
}

pub(crate) fn fit_loaded_document(
    host: &mut WidgetHostNative,
    window: Option<&winit::window::Window>,
) {
    let (vw, vh) = viewport_size_for_window(window);
    if host.workspace_visible() {
        host.apply_workspace_fit(vw, vh);
    } else {
        host.fit_content_to_viewport(vw, vh);
    }
    // A shared document (one carrying a share recipe) opens in the Studio
    // workspace with its Make-one-like-this banner; any other stays put.
    host.adopt_shared_recipe_view(vw, vh);
    host.mark_editor_state_dirty();
}

pub(crate) fn requires_background_save_as_fork(state: &EditorState) -> bool {
    let collab = &state.editor_ui.collab;
    if collab.authenticated_session().is_some()
        || collab.pending_edit != op_editor_core::CollabPendingEditUi::None
    {
        return true;
    }
    // Authentication metadata is intentionally absent during these
    // transitions. Fail closed until the runtime returns to a genuinely
    // unbound phase.
    !matches!(
        collab.phase,
        op_editor_core::CollabConnectionPhase::Idle
            | op_editor_core::CollabConnectionPhase::Discovering
    )
}

/// Legacy synchronous Save As. Standalone documents still use the native
/// dialog directly; a collaboration identity is routed back to the desktop's
/// background fork dispatcher before any picker or write can run.
pub fn handle_save_as(
    host: &mut WidgetHostNative,
    current_path: &mut Option<PathBuf>,
    window: Option<&winit::window::Window>,
) -> SaveActionOutcome {
    handle_save_as_with(host, current_path, window, save_as_dialog, |host, error| {
        eprintln!("[save as] {error}");
        show_error_dialog(host, ErrorKind::Save, None, &error.to_string());
    })
}

fn handle_save_as_with(
    host: &mut WidgetHostNative,
    current_path: &mut Option<PathBuf>,
    window: Option<&winit::window::Window>,
    save: impl FnOnce(&EditorState) -> Result<Option<PathBuf>, DocIoError>,
    report_error: impl FnOnce(&WidgetHostNative, &DocIoError),
) -> SaveActionOutcome {
    if requires_background_save_as_fork(host.editor_state()) {
        return SaveActionOutcome::BackgroundForkRequired;
    }
    match save(host.editor_state()) {
        Ok(Some(path)) => {
            crate::settings_io::touch_recent(host, &path);
            // Mirror handle_save: refresh the in-chrome file name too, not
            // just the OS window title — without this, first Save As writes
            // the file but the TopBar keeps showing "Untitled".
            set_display_name(host, Some(&path));
            host.editor_state_mut().mark_saved_revision();
            *current_path = Some(path);
            refresh_title(current_path, window);
            SaveActionOutcome::Saved
        }
        Ok(None) => SaveActionOutcome::Cancelled,
        Err(e) => {
            report_error(host, &e);
            SaveActionOutcome::Failed
        }
    }
}

/// A document read from disk, not yet installed anywhere.
pub(crate) struct LoadedDocument {
    pub(crate) state: EditorState,
    pub(crate) bound_path: PathBuf,
    /// The thumbnail registry the file carried (see
    /// [`op_host_native::widget_host::capture_loaded_thumbnails`]).
    pub(crate) thumbs: jian_ops_schema::image_thumbs::ImageThumbSnapshot,
    /// Home or an ordinary workspace was showing when the open began, so the
    /// document should open in the simple reading view.
    pub(crate) open_in_normal_mode: bool,
    /// `Some` when the file was empty and opened as a blank document (see
    /// `doc_io::empty_file`): it is already formatted on disk, or could not
    /// be and is unsaved.
    pub(crate) empty_file: Option<EmptyFileOutcome>,
    /// SHA-256 of the file bytes the document was parsed from, for the disk
    /// baseline; `None` when there were none (empty file) or the file is huge.
    pub(crate) content_hash: Option<op_host_services::content_hash::ContentHash>,
}

/// Read `path` for an open. `initialize_empty` is the user-facing open path's
/// opt-in to format an empty `.op` file; replacements that only re-read a
/// file (Git reloads) never write to it.
fn read_for_open(
    path: &std::path::Path,
    locale: op_editor_core::Locale,
    initialize_empty: bool,
) -> Result<OpenedEditorState, DocIoError> {
    if initialize_empty {
        return load_initializing_empty_op_file(path, locale);
    }
    load_editor_state_with_report(path, locale).map(|loaded| OpenedEditorState {
        loaded,
        empty_file: None,
    })
}

/// Read and prepare a document file without touching the live editor: gate,
/// parse, optional legacy-schema upgrade. `Ok(None)` means a collaboration
/// session refused the open. `carry_app_preferences` copies the live app
/// preferences onto the loaded state, which an in-place replacement needs
/// because it swaps the whole state; a new tab keeps the live app state and
/// takes only the document, so it passes `false`. `initialize_empty` lets an
/// empty `.op` file open as a blank document and be formatted on disk; callers
/// run it only after every guard (path already open, switch blocked) passed.
pub(crate) fn load_document(
    host: &mut WidgetHostNative,
    path: &std::path::Path,
    carry_app_preferences: bool,
    initialize_empty: bool,
) -> Result<Option<LoadedDocument>, DocumentOpenError> {
    if !host.gate_collaboration_action(
        op_editor_core::CollabGateAction::ReplaceDocument,
        op_editor_core::CollabEditSource::User,
    ) {
        return Ok(None);
    }
    // Home, its recent list, and an ordinary workspace all open into the
    // same simple view. A hidden workspace can belong to a professional
    // editor, so its existence (or the startup preference) is not the mode.
    let open_in_normal_mode = host.home_visible() || host.workspace_visible();
    let loaded_source_state = crate::figma_import_session::capture_output_state(path)?;
    let locale = host.editor_state().editor_ui.locale;
    // Loading activates the file's thumbnails process-wide; bracket it so the
    // document on screen keeps its own until this one is installed.
    let (opened, thumbs) = op_host_native::widget_host::capture_loaded_thumbnails(|| {
        read_for_open(path, locale, initialize_empty)
    });
    crate::heap_pressure::schedule_relief("document load parse");
    let OpenedEditorState { loaded, empty_file } = opened?;
    let content_hash = loaded.content_hash;
    let mut state = loaded.state;
    if carry_app_preferences {
        preserve_app_preferences(host.editor_state(), &mut state);
    }
    state.editor_ui.home.hide();
    let bound_path = crate::legacy_op_upgrade::prompt_and_save(
        &mut state,
        path,
        &loaded.report,
        loaded_source_state,
    )?;
    set_file_name_display(&mut state, Some(&bound_path));
    state.clear_selection();
    if matches!(empty_file, Some(EmptyFileOutcome::NotWritable(_))) {
        // The blank is not on disk, so the tab starts unsaved and Save retries.
        state.mark_document_changed();
    }
    eprintln!(
        "[open] {} active-page top-level nodes",
        state.active_children().len()
    );
    Ok(Some(LoadedDocument {
        state,
        bound_path,
        thumbs,
        open_in_normal_mode,
        empty_file,
        content_hash,
    }))
}

/// Replace the document on screen with the file at `path`. Git reloads use
/// this; opening a file for the user goes through a new tab instead.
fn load_into_host(
    host: &mut WidgetHostNative,
    path: &std::path::Path,
) -> Result<Option<PathBuf>, DocumentOpenError> {
    let Some(loaded) = load_document(host, path, true, false)? else {
        return Ok(None);
    };
    let LoadedDocument {
        state,
        bound_path,
        thumbs,
        open_in_normal_mode,
        empty_file: _,
        content_hash: _,
    } = loaded;
    if !host.replace_editor_state(state) {
        return Ok(None);
    }
    jian_ops_schema::image_thumbs::restore_snapshot(thumbs);
    if open_in_normal_mode {
        open_loaded_normal_workspace(host);
    }
    host.editor_state_mut().mark_saved_revision();
    host.force_rotate_layer_panel_owner();
    host.mark_editor_state_dirty();
    host.arm_missing_fonts_detection();
    Ok(Some(bound_path))
}

/// Reopen existing work without inventing a generation or carrying the
/// previous document's brief, task family, selection, or running state.
pub(crate) fn open_loaded_normal_workspace(host: &mut WidgetHostNative) {
    let now_ms = host.now_ms();
    let state = host.editor_state_mut();
    op_editor_core::work_identity::open_for_reading(state, now_ms);
    let ui = &mut state.editor_ui;
    ui.entry_surface = op_editor_core::EntrySurface::Home;
    ui.workspace.view = op_editor_core::WorkspaceView::default_for(ui.workspace.family);
    ui.workspace.previous_tool = Some(state.tool);
    ui.enter_chat_tab();
    state.tool = op_editor_core::Tool::Hand;
}

/// Cmd+O — pop the Open dialog. The caller opens the chosen file in a new tab.
pub(crate) fn pick_open_path(host: &WidgetHostNative) -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_title(op_i18n::translate(
            host.editor_state().editor_ui.locale,
            "dialog.pickerOpenTitle",
        ))
        .add_filter(op_editor_ui::PRODUCT_NAME, DOCUMENT_EXTENSIONS)
        .pick_file()
}

/// Replace the document on screen with the file at `path`, without a picker.
/// Git reloads use this; the user-facing open paths open a new tab instead
/// (`DesktopApp::open_document_tab`).
pub fn open_path(
    host: &mut WidgetHostNative,
    path: PathBuf,
    current_path: &mut Option<PathBuf>,
    window: Option<&winit::window::Window>,
) -> bool {
    match load_into_host(host, &path) {
        Ok(Some(bound_path)) => {
            fit_loaded_document(host, window);
            crate::settings_io::touch_recent(host, &bound_path);
            *current_path = Some(bound_path);
            refresh_title(current_path, window);
            true
        }
        Ok(None) => false,
        Err(e) => {
            eprintln!("[open] {e}");
            show_error_dialog(host, ErrorKind::Open, Some(&path), &e.to_string());
            false
        }
    }
}

/// Build the layout-resolved scene from the live editor state and
/// dispatch its configured export format to `path`.
///
/// Reports `op_host_services::export::ExportError` — the reason the export
/// core already classified. The only consumer renders it through `Display`
/// (stderr line + the native error dialog's detail body), which is
/// transparent, so the text the user sees is unchanged.
/// The shared "where do I write this export" picker. Both export actions
/// go through it so they cannot drift apart on title, filter or locale.
fn pick_export_path(
    host: &WidgetHostNative,
    filter_label: &str,
    filter_exts: &[&str],
    default_name: &str,
) -> Option<std::path::PathBuf> {
    rfd::FileDialog::new()
        .set_title(op_i18n::translate(
            host.editor_state().editor_ui.locale,
            "dialog.pickerExportTitle",
        ))
        .add_filter(filter_label, filter_exts)
        .set_file_name(default_name)
        .save_file()
}

/// Name the export save dialog opens pre-filled with:
/// `<document>-<node>.<ext>`, from the shared derivation the browser
/// download also uses, so the same document and selection produce the
/// same file name on either host.
pub(crate) fn export_dialog_default_name(state: &EditorState) -> String {
    op_editor_core::export_name::default_export_file_name(state)
}

fn export_editor_state_to_path(
    state: &EditorState,
    path: &std::path::Path,
) -> Result<(), op_host_services::export::ExportError> {
    op_host_services::export::export_editor_state_to_path(
        state,
        &op_host_services::export::EditorExportScope::Configured,
        path,
    )
}

/// Route a `FileAction` raised by the file-menu dispatcher to the
/// matching dialog flow. The returned [`ActionOutcome`] tells the
/// runner which post-action bookkeeping to run — see its variant
/// docs.
pub fn run_action(
    action: op_editor_core::editor_ui_state::FileAction,
    host: &mut WidgetHostNative,
    current_path: &mut Option<PathBuf>,
    window: Option<&winit::window::Window>,
) -> ActionOutcome {
    use op_editor_core::editor_ui_state::FileAction;
    match action {
        FileAction::New => {
            if !crate::persistence_replace_guard::confirm_replace(host, current_path, window) {
                return ActionOutcome::Noop;
            }
            if !host.gate_collaboration_action(
                op_editor_core::CollabGateAction::ReplaceDocument,
                op_editor_core::CollabEditSource::User,
            ) {
                return ActionOutcome::Noop;
            }
            let mut state = EditorState::starter();
            preserve_app_preferences(host.editor_state(), &mut state);
            state.editor_ui.home.hide();
            if !host.replace_editor_state(state) {
                return ActionOutcome::Noop;
            }
            let (vw, vh) = viewport_size_for_window(window);
            host.fit_content_to_viewport(vw, vh);
            host.editor_state_mut().mark_saved_revision();
            // Fresh starter document restarts at revision 0 / page 0 — rotate the
            // LayerPanel cache owner so the next paint rebuilds (same aliasing as
            // the Open path).
            host.force_rotate_layer_panel_owner();
            host.mark_editor_state_dirty();
            *current_path = None;
            refresh_title(current_path, window);
            ActionOutcome::Saved
        }
        FileAction::Home => {
            host.editor_state_mut().editor_ui.entry_surface = op_editor_core::EntrySurface::Home;
            host.editor_state_mut().editor_ui.home.visible = true;
            host.mark_editor_state_dirty();
            ActionOutcome::Noop
        }
        // Opening a file is a tab operation: `DesktopApp::run_file_action` takes it
        // before it can reach here.
        FileAction::Open => ActionOutcome::Noop,
        FileAction::Save => handle_save(host, current_path, window).into_action_outcome(),
        FileAction::SaveAs => handle_save_as(host, current_path, window).into_action_outcome(),
        FileAction::ExportImage => {
            // main.rs intercepts ExportImage to open the picker; this
            // fallback keeps external callers working.
            host.editor_state_mut().editor_ui.open_export_dialog();
            host.mark_editor_state_dirty();
            ActionOutcome::Noop
        }
        FileAction::ExportImageConfirm => {
            use op_editor_core::editor_ui_state::ExportFormat as Fmt;
            let fmt = host.editor_state().editor_ui.export_format;
            let (filter_label, filter_exts): (&str, &[&str]) = match fmt {
                Fmt::Png => ("PNG", &["png"]),
                Fmt::Jpeg => ("JPEG", &["jpg", "jpeg"]),
                Fmt::Webp => ("WEBP", &["webp"]),
                Fmt::Svg => ("SVG", &["svg"]),
                Fmt::Pdf => ("PDF", &["pdf"]),
            };
            let default_name = export_dialog_default_name(host.editor_state());
            if let Some(path) = pick_export_path(host, filter_label, filter_exts, &default_name) {
                let result = export_editor_state_to_path(host.editor_state(), &path);
                if let Err(e) = result {
                    eprintln!("[export-image] {e}");
                    show_error_dialog(host, ErrorKind::Export, Some(&path), &e.to_string());
                }
            }
            ActionOutcome::Noop
        }
        FileAction::ExportMotionConfirm => {
            use op_host_services::export::{self, EditorExportScope};
            let Some(request) = host
                .editor_state_mut()
                .editor_ui
                .motion_export
                .pending
                .take()
            else {
                return ActionOutcome::Noop;
            };
            let format = request.format;
            let scope = EditorExportScope::Motion(request);
            let name = export::default_export_file_name(host.editor_state(), &scope);
            if let Some(path) = pick_export_path(host, format.label(), &[format.extension()], &name)
            {
                if let Err(error) =
                    export::export_editor_state_to_path(host.editor_state(), &scope, &path)
                {
                    eprintln!("[export-motion] {error}");
                    show_error_dialog(host, ErrorKind::Export, Some(&path), &error.to_string());
                }
            }
            ActionOutcome::Noop
        }
        FileAction::ExportDeckPdfSelection => {
            // The same picker and the same exporter as the PDF branch
            // above, with the board list narrowed to the selection. It
            // does NOT go through `export_editor_state_to_path`: that
            // function's job is "render this document in
            // `export_format`", and the scope here belongs to the action
            // rather than to the format.
            let boards =
                op_editor_core::preview_slideshow::selected_page_boards(host.editor_state());
            if let Some(path) = pick_export_path(host, "PDF", &["pdf"], "openpencil-slides.pdf") {
                let result = op_host_services::export_pdf::export_deck_pdf_boards(
                    host.editor_state(),
                    &path,
                    &boards,
                );
                if let Err(e) = result {
                    eprintln!("[export-deck-pdf-selection] {e}");
                    show_error_dialog(host, ErrorKind::Export, Some(&path), &e.to_string());
                }
            }
            ActionOutcome::Noop
        }
        FileAction::ExportAllFrames => {
            host.editor_state_mut()
                .editor_ui
                .image_panel
                .close_popovers();
            crate::persistence_export_batch::handle_export_all_frames(host);
            ActionOutcome::Noop
        }
        FileAction::ExportSlideshowHtml => {
            host.editor_state_mut()
                .editor_ui
                .image_panel
                .close_popovers();
            crate::persistence_export_html::handle_export_slideshow_html(host);
            ActionOutcome::Noop
        }
        FileAction::ExportPptx => {
            host.editor_state_mut()
                .editor_ui
                .image_panel
                .close_popovers();
            crate::persistence_export_pptx::handle_export_pptx(host);
            ActionOutcome::Noop
        }
        FileAction::Share => {
            host.editor_state_mut()
                .editor_ui
                .image_panel
                .close_popovers();
            crate::persistence_share::handle_share(host, current_path.as_deref());
            ActionOutcome::Noop
        }
        FileAction::CopyImageCredits => {
            crate::image_credits_host::copy_image_credits(host);
            ActionOutcome::Noop
        }
        FileAction::OpenThirdPartyNotices => {
            crate::notices_host::open_third_party_notices();
            ActionOutcome::Noop
        }
        FileAction::OpenRecent(i) => {
            let Some(entry) = host.editor_state().editor_ui.recent_files.get(i).cloned() else {
                return ActionOutcome::Noop;
            };
            if !crate::persistence_replace_guard::confirm_replace(host, current_path, window) {
                return ActionOutcome::Noop;
            }
            let path = std::path::PathBuf::from(&entry.path);
            match load_into_host(host, &path) {
                Ok(Some(bound_path)) => {
                    fit_loaded_document(host, window);
                    crate::settings_io::touch_recent(host, &bound_path);
                    *current_path = Some(bound_path);
                    refresh_title(current_path, window);
                    ActionOutcome::Saved
                }
                Ok(None) => ActionOutcome::Noop,
                Err(e) => {
                    // File missing / parse failure → tell the user and
                    // drop the stale entry from recents.
                    eprintln!("[open-recent] {e}; pruning {}", entry.path);
                    show_error_dialog(host, ErrorKind::Open, Some(&path), &e.to_string());
                    host.editor_state_mut()
                        .editor_ui
                        .recent_files
                        .retain(|r| r.path != entry.path);
                    host.mark_editor_state_dirty();
                    ActionOutcome::Noop
                }
            }
        }
        FileAction::ClearRecent => {
            host.editor_state_mut().editor_ui.recent_files.clear();
            host.mark_editor_state_dirty();
            ActionOutcome::Noop
        }
        FileAction::ImportHtml => {
            if !host.gate_collaboration_action(
                op_editor_core::CollabGateAction::ReplaceDocument,
                op_editor_core::CollabEditSource::Import,
            ) {
                return ActionOutcome::Noop;
            }
            let path = match rfd::FileDialog::new()
                .set_title(op_i18n::translate(
                    host.editor_state().editor_ui.locale,
                    "dialog.pickerOpenTitle",
                ))
                .add_filter("HTML / ZIP", &["html", "htm", "zip"])
                .pick_file()
            {
                Some(p) => p,
                None => return ActionOutcome::Noop,
            };
            // Same worker-thread rationale as the Figma branch: the CSS
            // cascade + resource fetch takes seconds on a real page.
            ActionOutcome::HtmlImportStarted(path)
        }
        FileAction::ImportFigma => {
            if !host.gate_collaboration_action(
                op_editor_core::CollabGateAction::ReplaceDocument,
                op_editor_core::CollabEditSource::Import,
            ) {
                return ActionOutcome::Noop;
            }
            let path = match rfd::FileDialog::new()
                .set_title(op_i18n::translate(
                    host.editor_state().editor_ui.locale,
                    "dialog.pickerOpenTitle",
                ))
                .add_filter("Figma", &["fig"])
                .pick_file()
            {
                Some(p) => p,
                None => return ActionOutcome::Noop,
            };
            // Spawn the parse on a worker thread so the UI keeps
            // repainting (a 2–3 MB .fig with hundreds of nodes takes
            // multiple seconds; running it on the main thread freezes
            // the window). The desktop runner picks up the session in
            // the next `RedrawRequested` pump and applies the result
            // when it lands.
            ActionOutcome::FigmaImportStarted(path)
        }
        FileAction::FinishFigmaImport(selection) => ActionOutcome::FigmaImportSelection(selection),
        FileAction::ImportImageOrSvg => {
            if host.gate_collaboration_action(
                op_editor_core::CollabGateAction::Document(
                    op_editor_core::CollabDocumentMutation::Unsupported(
                        op_editor_core::CollabUnsupportedFeature::ExternalAssets,
                    ),
                ),
                op_editor_core::CollabEditSource::Import,
            ) {
                crate::persistence_image::handle_import_image_or_svg(host);
            }
            ActionOutcome::Noop
        }
        FileAction::PickFillImage => {
            if host.gate_collaboration_action(
                op_editor_core::CollabGateAction::Document(
                    op_editor_core::CollabDocumentMutation::Unsupported(
                        op_editor_core::CollabUnsupportedFeature::ExternalAssets,
                    ),
                ),
                op_editor_core::CollabEditSource::Import,
            ) {
                crate::persistence_image::handle_pick_fill_image(host);
            }
            ActionOutcome::Noop
        }
        FileAction::RelinkImage => {
            if host.gate_collaboration_action(
                op_editor_core::CollabGateAction::Document(
                    op_editor_core::CollabDocumentMutation::Unsupported(
                        op_editor_core::CollabUnsupportedFeature::ExternalAssets,
                    ),
                ),
                op_editor_core::CollabEditSource::Import,
            ) {
                crate::persistence_image::handle_relink_image(host);
            }
            ActionOutcome::Noop
        }
    }
}

// `import_figma_into_host` (synchronous parse) was retired in favour
// of `figma_import_session::spawn_approved`, which moves the parse to a worker
// thread and pumps the result back through a channel each frame.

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
fn show_error_dialog(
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

#[cfg(test)]
#[path = "persistence_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "persistence_open_mode_tests.rs"]
mod open_mode_tests;
