//! Argv helpers for the desktop binary: the `--live-mcp` port flag and the
//! check that rejects two headless modes in one invocation.

use std::ffi::OsStr;

/// Default port for the live MCP server when `--live-mcp` is passed
/// without an explicit port. Mirrors the TS `pen-mcp` default (3100)
/// and the `op` CLI default so the CLI finds the editor out of the box.
pub(crate) const DEFAULT_LIVE_MCP_PORT: u16 = 3100;

/// Parse `--live-mcp` / `--live-mcp=<port>` / `--live-mcp <port>` from
/// argv. Returns the requested live MCP port (the GUI then force-enables
/// `McpLiveServer` on it during `resumed()`), or `None` when the flag is
/// absent. `op start` uses this to bring up a live-rendering editor the
/// CLI can drive; double-clicking the app (no flag) keeps the persisted
/// settings-gated behavior.
pub(crate) fn live_mcp_port_from_argv() -> Option<u16> {
    parse_live_mcp_port(std::env::args().skip(1))
}

/// Pure `--live-mcp` parser (extracted for testing). Accepts
/// `--live-mcp`, `--live-mcp=<port>`, and `--live-mcp <port>`.
pub(crate) fn parse_live_mcp_port<I: Iterator<Item = String>>(args: I) -> Option<u16> {
    let mut args = args;
    while let Some(arg) = args.next() {
        if arg == "--live-mcp" {
            // An immediately-following numeric arg is the port; anything
            // else (a file path, another flag, or nothing) falls back to
            // the default — the non-port arg is left for argv scanners
            // that read the real process argv independently.
            if let Some(port) = args.next().and_then(|next| next.parse::<u16>().ok()) {
                return Some(port);
            }
            return Some(DEFAULT_LIVE_MCP_PORT);
        }
        if let Some(value) = arg.strip_prefix("--live-mcp=") {
            return Some(value.parse::<u16>().unwrap_or(DEFAULT_LIVE_MCP_PORT));
        }
    }
    None
}

pub(crate) fn conflicting_headless_modes<I, S>(args: I) -> Option<Vec<&'static str>>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    const MODE_FLAGS: [&str; 6] = [
        "--mcp",
        "--mcp-http",
        "--serve-web",
        "--tcc-selftest",
        "--render-shots",
        "--enrich-images",
    ];
    let mut requested = Vec::new();
    for arg in args {
        let arg = arg.as_ref();
        for mode in MODE_FLAGS {
            if arg == OsStr::new(mode) && !requested.contains(&mode) {
                requested.push(mode);
            }
        }
    }
    (requested.len() > 1).then_some(requested)
}
