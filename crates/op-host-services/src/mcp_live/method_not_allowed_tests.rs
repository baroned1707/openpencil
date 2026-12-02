//! A GET (the optional SSE stream) or DELETE (end session) on the MCP endpoint
//! gets `405 Method Not Allowed` with an `Allow` header, as the MCP Streamable
//! HTTP spec requires of a server with no SSE stream. A `400` made Claude Code
//! log "Failed to open SSE stream: Bad Request" and drop the connection.

use super::test_support::*;
use super::*;

fn send(method: &str, path: &str) -> String {
    let admission = LiveAdmission::new("tok".to_string(), TEST_PORT);
    let quit_flag = AtomicBool::new(false);
    let wake_ui: UiWake = Arc::new(|| {});
    let client_identity = Mutex::new(None);
    let (tx, _rx) = mpsc::channel::<UiRequest>();
    let request = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{TEST_PORT}\r\nAccept: text/event-stream\r\n\r\n"
    );
    let mut stream = MockStream::new(request);
    serve_connection(
        &mut stream,
        &UiSender::from(tx),
        &admission,
        &LiveDocuments::default(),
        &quit_flag,
        &wake_ui,
        &client_identity,
    )
    .expect("served");
    stream.response()
}

#[test]
fn get_and_delete_on_the_mcp_endpoint_are_405_with_an_allow_header() {
    for method in ["GET", "DELETE"] {
        for path in ["/mcp", "/mcp/lean"] {
            let response = send(method, path);
            assert!(
                response.starts_with("HTTP/1.1 405 Method Not Allowed"),
                "{method} {path}: {response}"
            );
            assert!(response.contains("Allow: POST, OPTIONS\r\n"), "{response}");
        }
    }
}

#[test]
fn a_post_is_not_affected() {
    let (response, _) = {
        let posted = post(
            "/mcp",
            "",
            r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#,
            &LiveDocuments::default(),
            TestResolver::single(EditorState::new()),
            None,
        );
        (posted.response, posted.ui.seen)
    };
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
}
