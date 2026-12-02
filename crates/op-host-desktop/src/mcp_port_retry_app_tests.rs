//! App-level tests for the bounded retry of a busy configured MCP port
//! (`mcp_port_retry` + `reconcile_mcp_server_from_settings`). Each test holds a
//! real loopback listener to occupy the port and drives time with a fake clock,
//! so nothing sleeps.

use crate::mcp_port_retry::tests::FakeClock;
use crate::mcp_port_retry::{McpPortRecovery, RetryPolicy};
use crate::{mcp_integrations, DesktopApp};
use op_editor_core::agent_settings::McpCli;
use std::net::TcpListener;
use std::time::Duration;

const STEP: Duration = Duration::from_millis(250);

fn occupied_port() -> (TcpListener, u16) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind busy port");
    let port = listener.local_addr().expect("busy port addr").port();
    (listener, port)
}

/// An app whose user-enabled MCP server is configured for `port`, with a fake
/// clock driving the retry policy.
fn app_configured_for(port: u16) -> (DesktopApp, FakeClock) {
    let time = FakeClock::new();
    let mut app = DesktopApp::new(None);
    app.mcp_port_recovery = McpPortRecovery::with_clock(RetryPolicy::default(), time.clock());
    let settings = &mut app.host.editor_state_mut().editor_ui.agent_settings;
    settings.mcp_server.port = port;
    settings.mcp_server.running = true;
    (app, time)
}

fn saved_port(app: &DesktopApp) -> u16 {
    app.host
        .editor_state()
        .editor_ui
        .agent_settings
        .mcp_server
        .port
}

fn saved_running(app: &DesktopApp) -> bool {
    app.host
        .editor_state()
        .editor_ui
        .agent_settings
        .mcp_server
        .running
}

#[test]
fn busy_port_is_retried_without_blocking_and_reclaimed_once_released() {
    let (busy, port) = occupied_port();
    let (mut app, time) = app_configured_for(port);

    let started = std::time::Instant::now();
    assert!(
        !app.reconcile_mcp_server_from_settings(),
        "nothing changed yet: the port is only being retried"
    );
    assert!(started.elapsed() < Duration::from_secs(1), "must not block");
    assert!(!app.mcp_server_active(), "no random-port fallback yet");
    assert!(app.mcp_port_retry_deadline().is_some(), "wake is scheduled");

    // A reconcile triggered by an unrelated UI event before the next attempt
    // is due does nothing, even if the port has just been released.
    drop(busy);
    assert!(!app.reconcile_mcp_server_from_settings());
    assert!(!app.mcp_server_active());

    time.advance(STEP);
    assert!(app.reconcile_mcp_server_from_settings());
    let server = app.mcp_server.as_ref().expect("server on the saved port");
    assert_eq!(server.port(), port);
    assert_eq!(saved_port(&app), port);
    assert!(saved_running(&app));
    assert!(app.mcp_port_retry_deadline().is_none(), "retry finished");
    assert!(!app.reconcile_mcp_server_from_settings(), "no restart loop");
}

#[test]
fn retry_keeps_waiting_across_several_failed_attempts() {
    let (busy, port) = occupied_port();
    let (mut app, time) = app_configured_for(port);
    assert!(!app.reconcile_mcp_server_from_settings());
    for _ in 0..4 {
        time.advance(STEP);
        assert!(!app.reconcile_mcp_server_from_settings());
        assert!(!app.mcp_server_active());
    }
    drop(busy);
    time.advance(STEP);
    assert!(app.reconcile_mcp_server_from_settings());
    assert_eq!(app.mcp_server.as_ref().expect("server").port(), port);
    assert_eq!(saved_port(&app), port);
}

#[test]
fn exhausted_retry_falls_back_without_overwriting_the_saved_port() {
    let (_busy, port) = occupied_port();
    let (mut app, time) = app_configured_for(port);
    assert!(!app.reconcile_mcp_server_from_settings());

    let mut changed = false;
    for _ in 0..40 {
        time.advance(STEP);
        changed = app.reconcile_mcp_server_from_settings();
        if changed {
            break;
        }
        assert!(!app.mcp_server_active());
    }
    assert!(changed, "the fallback must start once the budget is spent");

    let fallback_port = app.mcp_server.as_ref().expect("fallback server").port();
    assert_ne!(fallback_port, port);
    assert_eq!(saved_port(&app), port, "saved port stays the user's choice");
    assert!(saved_running(&app));
    assert!(app.mcp_port_retry_deadline().is_none());
    // The fallback is remembered at runtime, so the next reconcile neither
    // restarts the server nor retries the busy port again.
    assert!(!app.reconcile_mcp_server_from_settings());
    assert_eq!(
        app.mcp_server.as_ref().expect("server").port(),
        fallback_port
    );
}

#[test]
fn changing_the_saved_port_replaces_the_fallback_server() {
    let (_busy, busy_port) = occupied_port();
    let (mut app, time) = app_configured_for(busy_port);
    assert!(!app.reconcile_mcp_server_from_settings());
    while !app.reconcile_mcp_server_from_settings() {
        time.advance(STEP);
    }
    let fallback_port = app.mcp_server.as_ref().expect("fallback").port();

    // The user picks a free port: the fallback server is replaced by it.
    let (listener, free_port) = occupied_port();
    drop(listener);
    app.host
        .editor_state_mut()
        .editor_ui
        .agent_settings
        .mcp_server
        .port = free_port;
    assert!(app.reconcile_mcp_server_from_settings());
    assert_eq!(app.mcp_server.as_ref().expect("server").port(), free_port);
    assert_ne!(free_port, fallback_port);
}

#[test]
fn bootstrap_keeps_cli_configs_on_the_saved_port_through_a_fallback() {
    let (_busy, port) = occupied_port();
    // Env-free CLI-integration home: bootstrap's detect/write target it.
    let home = std::env::temp_dir().join(format!(
        "openpencil-mcp-retry-bootstrap-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&home);
    mcp_integrations::set_cli_enabled_at_home(McpCli::Codex, true, port, &home)
        .expect("seed enabled Codex integration");

    let (mut app, time) = app_configured_for(port);
    app.mcp_integrations_home = Some(home.clone());
    app.host
        .editor_state_mut()
        .editor_ui
        .agent_settings
        .mcp_server
        .running = false;

    assert!(app.bootstrap_mcp_runtime_from_settings());
    assert!(!app.mcp_server_active(), "still retrying the saved port");
    while !app.mcp_server_active() {
        time.advance(STEP);
        app.reconcile_mcp_server_from_settings();
    }

    let fallback_port = app.mcp_server.as_ref().expect("fallback").port();
    assert_ne!(fallback_port, port);
    assert_eq!(saved_port(&app), port);
    let codex_config = std::fs::read_to_string(home.join(".codex").join("config.toml"))
        .expect("Codex config should be written");
    assert!(
        codex_config.contains(&format!("http://127.0.0.1:{port}/mcp")),
        "{codex_config}"
    );
    assert!(
        !codex_config.contains(&format!("http://127.0.0.1:{fallback_port}/mcp")),
        "{codex_config}"
    );
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn port_retry_poll_is_inert_when_nothing_is_waiting() {
    let (mut app, _time) = app_configured_for(0);
    assert!(!app.poll_mcp_port_retry());
    assert!(app.mcp_port_retry_deadline().is_none());
}
