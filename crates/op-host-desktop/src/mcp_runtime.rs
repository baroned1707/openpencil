//! Desktop-app glue for the live MCP server and terminal integrations.

use super::{mcp_integrations, DesktopApp};
use crate::mcp_document_resolver::DesktopDocumentResolver;
use crate::mcp_integrations::auth::LiveEndpoint;
use crate::mcp_port_retry::{Fallback, InUseOutcome};
use op_host_services::mcp_live::{DocumentListing, McpLiveError, McpLiveServer, McpPumpOutcome};

fn mark_external_document_replacement_dirty(state: &mut op_editor_core::EditorState) {
    // `replace_document` intentionally resets to a clean revision for Open.
    // A live MCP replacement is an external edit, not a disk load, so mint a
    // revision before the desktop's close/reload guards inspect it.
    state.mark_document_changed();
}

impl DesktopApp {
    pub(crate) fn bootstrap_mcp_runtime_from_settings(&mut self) -> bool {
        let detected_flags = match &self.mcp_integrations_home {
            Some(home) => mcp_integrations::detect_enabled_clis_at_home(home),
            None => mcp_integrations::detect_enabled_clis(),
        };
        let settings = &mut self.host.editor_state_mut().editor_ui.agent_settings;
        let mut changed = false;
        // Native CLI config is the source of truth at launch. In particular,
        // do not let a persisted OpenPencil toggle silently overwrite an
        // explicit `enabled = false` (or equivalent) written by the CLI.
        if settings.mcp_cli_enabled != detected_flags {
            settings.mcp_cli_enabled = detected_flags;
            changed = true;
        }
        let any_cli_enabled = settings.mcp_cli_enabled.iter().any(|enabled| *enabled);
        let port = settings.mcp_server.port;
        if any_cli_enabled && !settings.mcp_server.running {
            settings.mcp_server.running = true;
            changed = true;
        }
        if changed {
            self.host.mark_editor_state_dirty();
        }
        changed |= self.reconcile_mcp_server_from_settings();
        if any_cli_enabled {
            // `before` = nothing enabled forces a rewrite of every enabled
            // CLI with the current endpoint (full or lean profile).
            let lean = self
                .host
                .editor_state()
                .editor_ui
                .agent_settings
                .mcp_lean_profile;
            changed |= self.reconcile_mcp_cli_integrations(Some(([false; 13], port, lean)));
        }
        if self.mcp_server_active() {
            changed |= self.request_redraw(false);
        }
        changed
    }

    /// Reconcile the live MCP server against settings + the `--live-mcp`
    /// force flag. Returns `true` when the server's running-state or port
    /// changed (so the caller refreshes the discovery file). A forced
    /// (`op start`) launch starts the server WITHOUT mutating or persisting
    /// the user's settings — the runtime force port is updated to the bound
    /// port instead, so a one-off `op start` never rewrites saved prefs.
    ///
    /// A configured port that is busy (`AddrInUse`) is retried without
    /// blocking: one attempt per call once due, see `mcp_port_retry`. Only
    /// after the budget is spent does a random port take over, as a
    /// runtime-only fallback that leaves the saved port untouched.
    pub(crate) fn reconcile_mcp_server_from_settings(&mut self) -> bool {
        let changed = self.reconcile_mcp_server_state();
        self.sync_mcp_bearer_requirement();
        changed
    }

    /// Keep the running server's bearer requirement equal to the
    /// `mcp_require_token` setting. Cheap when nothing changed (no file access),
    /// so it runs on every reconcile.
    fn sync_mcp_bearer_requirement(&mut self) {
        let require = self
            .host
            .editor_state()
            .editor_ui
            .agent_settings
            .mcp_require_token;
        let Some(server) = self.mcp_server.as_ref() else {
            return;
        };
        if require != server.bearer_required() {
            server.set_bearer_token(self.required_bearer());
        }
    }

    /// The token the live server must demand, or `None` while the setting is
    /// off.
    ///
    /// If the token cannot be read or created the server is locked with a
    /// token nobody holds rather than left open: the user asked for the
    /// requirement, so failing open would silently drop it.
    fn required_bearer(&self) -> Option<String> {
        let require = self
            .host
            .editor_state()
            .editor_ui
            .agent_settings
            .mcp_require_token;
        if !require {
            return None;
        }
        Some(self.mcp_bearer_token().unwrap_or_else(|error| {
            eprintln!(
                "openpencil-desktop mcp: cannot read the MCP token ({error}); refusing all MCP \
                 requests until it can"
            );
            crate::mcp_port_file::new_bearer_token().unwrap_or_else(|_| "locked".to_string())
        }))
    }

    /// What a new live server starts with: the bearer requirement is in force
    /// from its first request, not from the next reconcile.
    fn live_options(&self) -> op_host_services::mcp_live::LiveOptions {
        op_host_services::mcp_live::LiveOptions {
            bearer_token: self.required_bearer(),
            extra_roots: self.documents.explicit_roots().snapshot(),
            log_dir: self.mcp_log_dir(),
            ..Default::default()
        }
    }

    /// Where the live server writes `mcp-live.log`: `logs/` beside the
    /// settings (under the injected home in a test), `None` when this machine
    /// has no settings directory.
    fn mcp_log_dir(&self) -> Option<std::path::PathBuf> {
        match &self.mcp_integrations_home {
            Some(home) => Some(home.join(".openpencil").join("logs")),
            None => op_host_services::settings_io::settings_dir().map(|dir| dir.join("logs")),
        }
    }

    /// The bearer token, from the settings directory (or the injected test
    /// directory).
    fn mcp_bearer_token(&self) -> std::io::Result<String> {
        match &self.mcp_integrations_home {
            Some(home) => {
                crate::mcp_port_file::load_or_create_bearer_token(&home.join(".openpencil"))
            }
            None => crate::mcp_port_file::bearer_token().unwrap_or_else(|| {
                Err(std::io::Error::other(
                    "no settings directory on this machine",
                ))
            }),
        }
    }

    fn reconcile_mcp_server_state(&mut self) -> bool {
        let setting_running = self
            .host
            .editor_state()
            .editor_ui
            .agent_settings
            .mcp_server
            .running;
        let setting_port = self
            .host
            .editor_state()
            .editor_ui
            .agent_settings
            .mcp_server
            .port;
        let forced = self.force_live_mcp_port.is_some();
        let desired = setting_running || forced;
        let port = self.force_live_mcp_port.unwrap_or(setting_port);

        if !desired {
            self.mcp_port_recovery.reset();
            // Report the change so the caller removes the stale port file.
            if let Some(mut server) = self.mcp_server.take() {
                server.stop();
                return true;
            }
            return false;
        }
        if self.mcp_server.as_ref().is_some_and(|server| {
            server.port() == port || self.mcp_port_recovery.is_fallback_for(port, server.port())
        }) {
            return false;
        }
        // A busy port is being retried: wait for the scheduled attempt.
        if !self.mcp_port_recovery.attempt_due(port) {
            return false;
        }
        let stopped_previous = match self.mcp_server.take() {
            Some(mut server) => {
                server.stop();
                true
            }
            None => false,
        };
        let start_error = match McpLiveServer::start_with_options(
            port,
            self.mcp_wake_callback(),
            self.live_options(),
        ) {
            Ok(server) => {
                let bound_port = server.port();
                self.mcp_port_recovery.reset();
                self.mcp_server = Some(server);
                self.note_bound_mcp_port(forced, setting_running, bound_port);
                return true;
            }
            Err(err) => err,
        };
        if port != 0 && matches!(start_error, McpLiveError::AddrInUse(_)) {
            match self.mcp_port_recovery.note_in_use(port) {
                InUseOutcome::RetryStarted => {
                    eprintln!(
                        "openpencil-desktop mcp: port {port} is in use, retrying before falling back"
                    );
                    return stopped_previous;
                }
                InUseOutcome::RetryLater => return stopped_previous,
                InUseOutcome::GiveUp => eprintln!(
                    "openpencil-desktop mcp: port {port} still in use after retrying ({start_error}); falling back to a random port"
                ),
            }
        } else {
            eprintln!("openpencil-desktop mcp: failed to start on {port}: {start_error}");
        }
        if port != 0 {
            match McpLiveServer::start_with_options(
                0,
                self.mcp_wake_callback(),
                self.live_options(),
            ) {
                Ok(server) => {
                    let bound_port = server.port();
                    eprintln!("openpencil-desktop mcp: fell back to 127.0.0.1:{bound_port}/mcp");
                    self.mcp_server = Some(server);
                    self.note_fallback_mcp_port(forced, port, bound_port);
                    return true;
                }
                Err(fallback_err) => {
                    eprintln!("openpencil-desktop mcp: fallback start failed: {fallback_err}");
                }
            }
        }
        // Couldn't start. Only clear the *persisted* toggle when the
        // user (not the transient force flag) requested it.
        if setting_running && !forced {
            self.host
                .editor_state_mut()
                .editor_ui
                .agent_settings
                .mcp_server
                .running = false;
            self.host.mark_editor_state_dirty();
        }
        true
    }

    /// Event-loop wake hook: make the next bind attempt once a retry of the
    /// busy configured port is due. Returns `true` when the server state
    /// changed (the caller republishes the discovery file and repaints).
    pub(crate) fn poll_mcp_port_retry(&mut self) -> bool {
        if !self.mcp_port_recovery.retry_due() {
            return false;
        }
        let settings_before = op_host_services::settings_io::fingerprint(self.host.editor_state());
        let changed = self.reconcile_mcp_server_from_settings();
        if changed {
            self.publish_live_mcp_port();
        }
        op_host_services::settings_io::save_if_changed(self.host.editor_state(), settings_before);
        changed
    }

    /// When the event loop must wake to retry the busy configured port.
    pub(crate) fn mcp_port_retry_deadline(&self) -> Option<std::time::Instant> {
        self.mcp_port_recovery.next_deadline()
    }

    fn mcp_wake_callback(&self) -> impl Fn() + Send + Sync + 'static {
        let proxy = self.mcp_wake_proxy.clone();
        move || {
            if let Some(proxy) = proxy.as_ref() {
                let _ = proxy.send_event(super::DesktopEvent::McpWake);
            }
        }
    }

    /// Record the actually-bound MCP port. A forced (`--live-mcp`) launch
    /// updates the runtime force port only — never the persisted settings —
    /// so later reconciles see the bound port and don't restart, and a
    /// one-off `op start` leaves saved prefs untouched. A user-enabled
    /// server persists the bound port into settings (existing behavior).
    fn note_bound_mcp_port(&mut self, forced: bool, setting_running: bool, bound: u16) {
        if forced {
            self.force_live_mcp_port = Some(bound);
        } else if setting_running {
            let settings = &mut self
                .host
                .editor_state_mut()
                .editor_ui
                .agent_settings
                .mcp_server;
            if settings.port != bound {
                settings.port = bound;
                self.host.mark_editor_state_dirty();
            }
        }
    }

    /// Record that the server runs on a random fallback port because the
    /// configured one stayed busy. Runtime-only: the saved port is NOT
    /// overwritten, so the next launch (and every already-written client
    /// config) still targets the user's port. A forced launch tracks the
    /// bound port in `force_live_mcp_port`, as before.
    fn note_fallback_mcp_port(&mut self, forced: bool, configured: u16, bound: u16) {
        if forced {
            self.force_live_mcp_port = Some(bound);
        } else {
            self.mcp_port_recovery
                .set_fallback(Fallback { configured, bound });
        }
    }

    /// Every open document as the live MCP server reports it: the tab rows
    /// plus each document's file. Cheap — no filesystem access. The on-screen
    /// document's path is refreshed first, so a file bound a moment ago (for
    /// instance by `create_document`) is already listed and a `filePath`
    /// argument naming it is refused instead of edited on disk behind the
    /// editor.
    pub(crate) fn mcp_document_listings(&mut self) -> Vec<DocumentListing> {
        self.sync_active_slot();
        let locale = self.host.editor_state().editor_ui.locale;
        let untitled = op_i18n::translate(locale, "common.untitled");
        let paths = self.documents.slot_paths();
        self.documents
            .tab_views(self.document_is_dirty(), untitled)
            .into_iter()
            .zip(paths)
            .map(|(tab, path)| DocumentListing {
                id: tab.id,
                label: tab.label,
                path,
                project: tab.project,
                dirty: tab.dirty,
                active: tab.active,
                status: tab.status,
                nonce: None,
            })
            .collect()
    }

    /// Make the file `create_document` just wrote this document's own, the way
    /// a user Save As does. The pump already marked the document saved and set
    /// its file name (in the same step as the write, so no other request could
    /// land between them); what is left is the desktop-side state that follows
    /// a document's file: its path, recent files, Git binding and window title,
    /// the tab row, and the live server's view of the open files.
    fn bind_created_document(&mut self, path: std::path::PathBuf) {
        // Same contract as a completed Save: an import still running would
        // later replace the document that was just persisted.
        crate::figma_import_session::cancel(&mut self.host, &mut self.current_figma_import);
        crate::html_import_session::cancel(&mut self.host, &mut self.current_html_import);
        self.runs.image_search.reset();
        self.current_path = Some(path.clone());
        crate::settings_io::touch_recent(&mut self.host, &path);
        self.rebind_git_session_for_current_path();
        self.publish_document_tabs();
        self.host.mark_editor_state_dirty();
    }

    /// `bind_created_document` for a document that is not on screen: it is
    /// bound to its new file in its registry slot (the on-screen document's
    /// path, Git binding and window title are not its business).
    fn bind_created_parked_document(
        &mut self,
        id: op_editor_core::DocumentId,
        path: std::path::PathBuf,
    ) {
        if let Some(index) = self.documents.index_of(id) {
            if let Some(slot) = self.documents.slot_mut(index) {
                slot.local.path = Some(path.clone());
            }
        }
        crate::settings_io::touch_recent(&mut self.host, &path);
        self.publish_document_tabs();
        self.host.mark_editor_state_dirty();
    }

    /// The external-edit mark of a whole-document replacement, applied to the
    /// parked document that was replaced rather than to the one on screen.
    fn mark_parked_document_replaced(&mut self, id: op_editor_core::DocumentId) {
        let Some(index) = self.documents.index_of(id) else {
            return;
        };
        let Some(mut parked) = self.documents.take_parked(index) else {
            return;
        };
        self.host.with_parked_document(&mut parked, |host| {
            mark_external_document_replacement_dirty(host.editor_state_mut());
        });
        self.documents.restore_parked(index, parked);
    }

    pub(crate) fn poll_mcp_server(&mut self) -> bool {
        if self.mcp_server.is_none() {
            return false;
        }
        self.sync_mcp_project_roots();
        // Every open file needs its recorded state before an in-place save
        // can be checked against it.
        self.sweep_disk_baselines();
        let listings = self.mcp_document_listings();
        let (outcome, pending_design_md) = {
            let Some(server) = self.mcp_server.as_mut() else {
                return false;
            };
            let mut resolver =
                DesktopDocumentResolver::new(&mut self.host, &mut self.documents, listings)
                    .with_save_context(&self.disk_baselines, self.save_session.is_active());
            let outcome = server.pump(&mut resolver);
            let pending_design_md = server.take_pending_design_md_request();
            (outcome, pending_design_md)
        };
        // Provider execution is deliberately outside the UI/server borrow and
        // on its own worker. This request contains bounded extension evidence,
        // not a snapshot of (or mutation to) the live document.
        if let Some(request) = pending_design_md {
            self.start_mcp_design_md_request(request);
        }
        self.apply_mcp_pump_outcome(&outcome)
    }

    /// Apply what one pump did, each follow-up to the document it names: a pump
    /// may have answered requests about several tabs, so none of them can be
    /// assumed to belong to the one on screen or to the last one answered.
    /// Returns whether the screen needs a repaint.
    pub(crate) fn apply_mcp_pump_outcome(&mut self, outcome: &McpPumpOutcome) -> bool {
        if outcome.layout_dirty {
            self.host.mark_editor_state_dirty();
        }
        for (id, path) in &outcome.created {
            if *id == self.documents.active_id() {
                self.bind_created_document(path.clone());
            } else {
                self.bind_created_parked_document(*id, path.clone());
            }
        }
        for (id, saved) in &outcome.saved_in_place {
            self.finish_in_place_save(*id, saved);
        }
        for id in &outcome.replaced {
            if *id == self.documents.active_id() {
                mark_external_document_replacement_dirty(self.host.editor_state_mut());
            } else {
                self.mark_parked_document_replaced(*id);
            }
        }
        if !outcome.replaced.is_empty() {
            // `ReplaceDocument` (whole-document MCP sync, e.g. TS
            // `setSyncDocument` parity) installs a fresh `EditorState` whose
            // revision restarts at 0 AND whose node ids can collide with ids
            // from the document just replaced — same aliasing risk as the
            // Figma-import path (see `app_handler.rs`'s
            // `figma_import_session::pump` handling). A gate-only
            // invalidation isn't enough here: stale `in_flight`/`completed`
            // node ids could suppress a same-id target in the new document,
            // or a still-pending job could apply its stale result to a
            // same-id node once it resolves. `reset()` drops the whole
            // session (sets + in-flight jobs + the scan gate) so the new
            // document starts clean.
            for id in &outcome.replaced {
                self.reset_image_search_of(*id);
            }
            self.last_painted_page = None;
            // The replaced document restarts at revision 0 / page 0, so its
            // LayerPanel row-model-cache key aliases the previous document's.
            // Rotate the owner so the next paint rebuilds the rows.
            self.host.force_rotate_layer_panel_owner();
        }
        outcome.repaint
    }

    pub(crate) fn mcp_server_active(&self) -> bool {
        self.mcp_server.is_some()
    }

    /// Consume a token-authed `op stop` (`openpencil/shutdown`) the live MCP
    /// server received. `true` once per request; the editor then runs it
    /// through the unsaved-changes prompts (`mcp_quit_confirmed`).
    pub(crate) fn take_mcp_shutdown_request(&self) -> bool {
        self.mcp_server
            .as_ref()
            .is_some_and(|server| server.take_shutdown_request())
    }

    /// Publish (or retract) the live MCP server's port to the TS-compatible
    /// discovery file `~/.openpencil/.op-mcp-port` so the `op` CLI can find this
    /// editor's on-screen canvas. Called from the app lifecycle (after the
    /// launch bootstrap and after a settings-driven reconcile), NOT from
    /// `reconcile_mcp_server_from_settings` itself — keeping reconcile free
    /// of filesystem side effects so unit tests don't touch the real home
    /// directory. Best-effort; failures are non-fatal.
    pub(crate) fn publish_live_mcp_port(&self) {
        match self.mcp_server.as_ref() {
            Some(server) => crate::mcp_port_file::write(server.port(), server.token()),
            None => crate::mcp_port_file::remove(),
        }
    }

    /// `before` is `(enabled flags, port, lean profile)` as they were before
    /// the event. A flipped flag writes or removes that CLI; a changed port or
    /// lean choice rewrites the endpoint of every enabled CLI; a flip of
    /// `mcp_require_token` rewrites every enabled CLI that can carry the
    /// `Authorization` header (adding it, or removing it again).
    ///
    /// With the token required, Grok Build, ZCode and DeepSeek Harness stop
    /// working: their configs are left without a header (see
    /// `mcp_integrations::auth`). So do editor-spawned ACP agents
    /// (`op_acp::McpHttpServer` has no header field) and the `op` CLI's own
    /// tool calls.
    pub(crate) fn reconcile_mcp_cli_integrations(
        &mut self,
        before: Option<([bool; 13], u16, bool)>,
    ) -> bool {
        let Some((before_flags, before_port, before_lean)) = before else {
            return false;
        };
        let settings = &self.host.editor_state().editor_ui.agent_settings;
        let after_flags = settings.mcp_cli_enabled;
        let port = settings.mcp_server.port;
        let lean = settings.mcp_lean_profile;
        let require_token = settings.mcp_require_token;
        let token_mode_changed = note_token_mode(require_token);
        let endpoint_changed = before_port != port || before_lean != lean;
        if before_flags == after_flags && !endpoint_changed && !token_mode_changed {
            return false;
        }
        // Only read (or create) the token when a config is about to be written.
        let bearer = if require_token {
            match self.mcp_bearer_token() {
                Ok(token) => Some(token),
                Err(error) => {
                    eprintln!("openpencil-desktop mcp: cannot read the MCP token ({error})");
                    None
                }
            }
        } else {
            None
        };
        let endpoint = LiveEndpoint {
            port,
            lean,
            bearer: bearer.as_deref(),
        };

        let home_override = self.mcp_integrations_home.clone();
        let mut reverted = false;
        for (idx, cli) in op_editor_core::agent_settings::McpCli::ALL
            .iter()
            .copied()
            .enumerate()
        {
            let flag_changed = before_flags[idx] != after_flags[idx];
            let rewrite_enabled = after_flags[idx]
                && (endpoint_changed
                    || (token_mode_changed && mcp_integrations::auth::supports_bearer_header(cli)));
            if !flag_changed && !rewrite_enabled {
                continue;
            }
            // Test override targets a temp home (env-free); production reads
            // the real home (+ `CODEX_HOME`).
            let result = match &home_override {
                Some(home) => mcp_integrations::set_cli_endpoint_at_home(
                    cli,
                    after_flags[idx],
                    endpoint,
                    home,
                ),
                None => mcp_integrations::set_cli_enabled(cli, after_flags[idx], endpoint),
            };
            if let Err(err) = result {
                eprintln!(
                    "openpencil-desktop mcp: failed to update {} integration: {err}",
                    cli.label()
                );
                if flag_changed {
                    self.host
                        .editor_state_mut()
                        .editor_ui
                        .agent_settings
                        .mcp_cli_enabled[idx] = before_flags[idx];
                    self.host.mark_editor_state_dirty();
                    reverted = true;
                }
            }
        }
        reverted
    }
}

thread_local! {
    /// The `mcp_require_token` value the integrations were last reconciled
    /// for, per thread (the UI thread in production; one test, one thread).
    static LAST_TOKEN_MODE: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// Record the current `mcp_require_token` and report whether it differs from
/// the one last recorded. The first call only records: nothing was written
/// under another mode before it.
fn note_token_mode(require_token: bool) -> bool {
    LAST_TOKEN_MODE
        .with(|last| last.replace(Some(require_token)))
        .is_some_and(|previous| previous != require_token)
}

#[cfg(test)]
#[path = "mcp_create_document_tests.rs"]
mod create_document_tests;

#[cfg(test)]
mod dirty_tests {
    use super::*;

    #[test]
    fn external_replace_is_dirty_even_though_replace_document_resets_revision() {
        let mut state = op_editor_core::EditorState::new();
        state.mark_saved_revision();
        state.replace_document(op_editor_core::EditorState::new().doc);
        assert!(!state.is_dirty(), "plain replace models a clean disk open");

        mark_external_document_replacement_dirty(&mut state);

        assert!(state.is_dirty());
        assert!(state.editor_ui.document_dirty);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use op_editor_core::agent_settings::McpCli;

    #[test]
    fn bootstrap_respects_native_disabled_state_over_persisted_toggle() {
        let home = std::env::temp_dir().join(format!(
            "openpencil-mcp-native-disabled-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join(".grok")).unwrap();
        std::fs::write(
            home.join(".grok/config.toml"),
            "[mcp_servers.openpencil]\nurl = \"http://127.0.0.1:3100/mcp\"\nenabled = false\n",
        )
        .unwrap();

        let mut app = DesktopApp::new(None);
        app.mcp_integrations_home = Some(home.clone());
        let index = McpCli::ALL
            .iter()
            .position(|cli| *cli == McpCli::GrokBuild)
            .unwrap();
        app.host
            .editor_state_mut()
            .editor_ui
            .agent_settings
            .mcp_cli_enabled[index] = true;

        assert!(app.bootstrap_mcp_runtime_from_settings());
        assert!(
            !app.host
                .editor_state()
                .editor_ui
                .agent_settings
                .mcp_cli_enabled[index]
        );
        assert!(!app.mcp_server_active());
        let _ = std::fs::remove_dir_all(home);
    }

    #[test]
    fn flipping_the_lean_profile_rewrites_every_enabled_integration() {
        let home = std::env::temp_dir().join(format!(
            "openpencil-mcp-lean-reconcile-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        let mut app = DesktopApp::new(None);
        app.mcp_integrations_home = Some(home.clone());
        let claude = McpCli::ClaudeCode.index();
        let config = home.join(".claude.json");
        // Every test in this process shares one sandboxed settings.json, so a
        // sibling test may have saved enabled CLIs or the lean profile that
        // `DesktopApp::new` just loaded. Start from a known baseline.
        {
            let settings = &mut app.host.editor_state_mut().editor_ui.agent_settings;
            settings.mcp_cli_enabled = [false; 13];
            settings.mcp_lean_profile = false;
        }

        // Enable Claude Code on the full catalog.
        let before = {
            let settings = &mut app.host.editor_state_mut().editor_ui.agent_settings;
            let before = (settings.mcp_cli_enabled, settings.mcp_server.port, false);
            settings.mcp_cli_enabled[claude] = true;
            before
        };
        assert!(!app.reconcile_mcp_cli_integrations(Some(before)));
        let text = std::fs::read_to_string(&config).unwrap();
        assert!(
            text.contains("/mcp\"") && !text.contains("/mcp/lean"),
            "{text}"
        );

        // Flip to lean: the already-enabled CLI is rewritten in place.
        let before = {
            let settings = &mut app.host.editor_state_mut().editor_ui.agent_settings;
            let before = (settings.mcp_cli_enabled, settings.mcp_server.port, false);
            settings.mcp_lean_profile = true;
            before
        };
        assert!(!app.reconcile_mcp_cli_integrations(Some(before)));
        let text = std::fs::read_to_string(&config).unwrap();
        assert!(text.contains("/mcp/lean\""), "{text}");

        // A CLI that is off is never written just because the profile moved.
        assert!(!home.join(".cursor").join("mcp.json").exists());
        let _ = std::fs::remove_dir_all(home);
    }
}

#[cfg(test)]
#[path = "mcp_runtime_token_tests.rs"]
mod runtime_token_tests;

#[cfg(test)]
#[path = "mcp_parked_document_tests.rs"]
mod parked_document_tests;

#[cfg(test)]
#[path = "mcp_parked_document_lens_tests.rs"]
mod parked_document_lens_tests;

#[cfg(test)]
#[path = "mcp_multi_document_e2e_support.rs"]
mod multi_document_e2e_support;

#[cfg(test)]
#[path = "mcp_multi_document_e2e_tests.rs"]
mod multi_document_e2e_tests;

#[cfg(test)]
#[path = "mcp_multi_document_e2e_lifecycle_tests.rs"]
mod multi_document_e2e_lifecycle_tests;

#[cfg(test)]
#[path = "mcp_pump_follow_up_tests.rs"]
mod pump_follow_up_tests;

#[cfg(test)]
#[path = "recovery_mcp_stop_tests.rs"]
mod recovery_mcp_stop_tests;
