// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! MCP session startup, replies, and shutdown through the daemon.

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::thread::JoinHandle;

use serde_json::{Value, json};

use super::{Home, eventually, is_running, project};

fn start(mut command: Command, root: &Path) -> (Child, JoinHandle<()>) {
    let mut child = command
        .arg("mcp")
        .current_dir(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    writeln!(
        child.stdin.as_mut().unwrap(),
        "{}",
        json!({"jsonrpc":"2.0","id":1,"method":"tools/call",
        "params":{"name":"vlie_eval","arguments":{"script":"workspace.files().total","no_sync":true},
        "_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28",
        "io.modelcontextprotocol/clientCapabilities":{}}}})
    )
    .unwrap();
    let stdout = child.stdout.take().unwrap();
    let (send, receive) = std::sync::mpsc::channel();
    let reader = std::thread::spawn(move || {
        let mut line = String::new();
        let mut reader = BufReader::new(stdout);
        reader.read_line(&mut line).unwrap();
        let _ = send.send(line);
        // Keep the output stream open until the session ends.
        assert!(reader.lines().next().is_none());
    });
    let line = receive
        .recv_timeout(super::PATIENCE)
        .unwrap_or_else(|error| {
            let _ = child.kill();
            panic!("MCP did not answer: {error}");
        });
    let answer: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(answer["result"]["isError"], false, "{answer}");
    assert_eq!(answer["result"]["content"][0]["text"], "2\n", "{answer}");
    (child, reader)
}

/// Answer a workspace request and close the input stream cleanly.
pub(super) fn mcp(command: Command, root: &Path) {
    let (mut child, reader) = start(command, root);
    drop(child.stdin.take());
    eventually("MCP exits after EOF", || {
        child.try_wait().unwrap().is_some()
    });
    assert!(child.wait().unwrap().success());
    reader.join().unwrap();
}

/// REQ-0761: MCP starts the matching daemon even before a check runs.
#[test]
fn mcp_starts_the_daemon() {
    let home = Home::new();
    let root = project();
    mcp(home.vlie(), root.path());
    home.only_daemon();
    assert_eq!(home.answered(), 1, "{}", home.log());
}

/// REQ-0676: stopping the daemon ends an MCP session whose input is still open.
#[test]
fn daemon_management_stops_open_mcp() {
    let home = Home::new();
    let root = project();
    let (mut child, reader) = start(home.vlie(), root.path());
    let pid = home.only_daemon();
    assert!(child.try_wait().unwrap().is_none());
    assert!(
        home.vlie()
            .args(["daemon", "stop"])
            .status()
            .unwrap()
            .success()
    );
    eventually("MCP client stops with input still open", || {
        child.try_wait().unwrap().is_some()
    });
    eventually("MCP daemon stops", || !is_running(pid));
    reader.join().unwrap();
}
