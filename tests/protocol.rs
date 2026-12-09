//! Drives the real binary over stdio, the way an MCP client does. No network
//! is involved: the server runs without credentials, which also checks that
//! it starts and explains itself in that state.

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

use serde_json::{Value, json};

/// Sends the handshake followed by `requests`, and returns the server's
/// responses to those requests in order.
fn exchange(requests: &[Value]) -> Vec<Value> {
    let mut server = Command::new(env!("CARGO_BIN_EXE_kanpla-mcp"))
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("the server binary starts");

    let mut stdin = server.stdin.take().unwrap();
    let mut send = |message: Value| writeln!(stdin, "{message}").unwrap();
    send(json!({
        "jsonrpc": "2.0",
        "id": 0,
        "method": "initialize",
        "params": {
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": { "name": "protocol-test", "version": "0" }
        }
    }));
    send(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
    for request in requests {
        send(request.clone());
    }
    // Closing stdin tells the server to finish and exit.
    drop(stdin);

    let stdout = BufReader::new(server.stdout.take().unwrap());
    let mut responses: Vec<Value> = stdout
        .lines()
        .map(|line| serde_json::from_str(&line.unwrap()).expect("stdout carries only JSON"))
        .collect();
    assert!(server.wait().unwrap().success());

    let handshake = responses.remove(0);
    assert_eq!(handshake["result"]["serverInfo"]["name"], "kanpla-mcp");
    assert_eq!(
        handshake["result"]["serverInfo"]["version"],
        env!("CARGO_PKG_VERSION")
    );
    responses.sort_by_key(|response| response["id"].as_i64());
    responses
}

fn call(id: i64, tool: &str, arguments: &Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "method": "tools/call",
        "params": { "name": tool, "arguments": arguments }
    })
}

fn error_text(response: &Value) -> &str {
    assert_eq!(response["result"]["isError"], true, "{response}");
    response["result"]["content"][0]["text"].as_str().unwrap()
}

#[test]
fn lists_only_read_only_tools() {
    let responses = exchange(&[json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" })]);
    let tools = responses[0]["result"]["tools"].as_array().unwrap();

    let names: Vec<&str> = tools
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        ["get_account", "get_menu", "get_orders", "list_modules"]
    );
    for tool in tools {
        assert_eq!(tool["annotations"]["readOnlyHint"], true, "{tool}");
        assert_eq!(tool["inputSchema"]["type"], "object", "{tool}");
        assert_eq!(tool["outputSchema"]["type"], "object", "{tool}");
        assert!(!tool["description"].as_str().unwrap().contains('\n'));
    }
}

#[test]
fn reports_missing_configuration_as_a_tool_error() {
    let responses = exchange(&[
        call(1, "list_modules", &json!({})),
        call(2, "get_menu", &json!({})),
        call(3, "get_orders", &json!({})),
        call(4, "get_account", &json!({})),
    ]);
    for response in &responses {
        let text = error_text(response);
        assert!(text.contains("KANPLA_EMAIL is required"), "{text}");
    }
}

#[test]
fn rejects_bad_arguments_before_touching_the_network() {
    let responses = exchange(&[
        call(1, "get_menu", &json!({ "date": "2026-02-30" })),
        call(
            2,
            "get_menu",
            &json!({ "date": "2026-12-10", "until": "2026-12-01" }),
        ),
        call(
            3,
            "get_menu",
            &json!({ "date": "2026-01-01", "until": "2026-12-31" }),
        ),
    ]);
    assert!(error_text(&responses[0]).contains("YYYY-MM-DD"));
    assert_eq!(
        error_text(&responses[1]),
        "until (2026-12-01) is before date (2026-12-10)"
    );
    assert!(error_text(&responses[2]).contains("longer than 31 days"));
}

#[test]
fn arguments_may_be_omitted_entirely() {
    let request = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": { "name": "get_menu" }
    });
    // The call gets as far as needing the configuration, so the (all
    // optional) arguments were accepted.
    let responses = exchange(&[request]);
    assert!(error_text(&responses[0]).contains("invalid Kanpla configuration"));
}

#[test]
fn unknown_tools_are_a_protocol_error() {
    let responses = exchange(&[call(1, "place_order", &json!({}))]);
    assert!(responses[0]["error"]["code"].is_i64(), "{}", responses[0]);
}
