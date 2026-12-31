// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::process::Stdio;

use serde_json::{Value, json};

#[test]
fn mcp_stdio_carries_only_protocol_frames() {
    let root = tempfile::tempdir().unwrap();
    let help = crate::vlie_command().arg("--help").output().unwrap();
    assert!(help.status.success());
    assert!(!String::from_utf8(help.stdout).unwrap().contains("mcp"));

    for args in [vec!["mcp"], vec!["mcp", "--root", "."]] {
        let mut child = crate::vlie_command()
            .args(args)
            .current_dir(root.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stdin = child.stdin.take().unwrap();
        for (id, method, params) in [
            (1, "server/discover", json!({})),
            (2, "resources/read", json!({"uri":"vlie://api"})),
            (
                3,
                "tools/call",
                json!({"name":"vlie_eval","arguments":{"script":"1 + 1"}}),
            ),
        ] {
            let mut params = params;
            params["_meta"] = json!({
                "io.modelcontextprotocol/protocolVersion":"2026-07-28",
                "io.modelcontextprotocol/clientCapabilities":{"roots":{}},
            });
            writeln!(
                stdin,
                "{}",
                json!({"jsonrpc":"2.0","id":id,"method":method,"params":params})
            )
            .unwrap();
        }
        let mut stdout = BufReader::new(child.stdout.take().unwrap());
        let mut frames = Vec::new();
        for _ in 0..3 {
            let mut line = String::new();
            assert!(stdout.read_line(&mut line).unwrap() > 0);
            assert!(line.ends_with('\n'));
            frames.push(serde_json::from_str::<Value>(&line).unwrap());
        }
        drop(stdin);
        let mut remaining = Vec::new();
        stdout.read_to_end(&mut remaining).unwrap();
        assert!(remaining.is_empty());

        let output = child.wait_with_output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(frames.iter().all(|frame| frame["jsonrpc"] == "2.0"));
        assert_eq!(frames[0]["id"], 1);
        assert_eq!(frames[1]["result"]["contents"][0]["uri"], "vlie://api");
        assert_eq!(frames[2]["result"]["isError"], false);
        assert_eq!(frames[2]["result"]["content"][0]["text"], "2\n");
    }

    let invalid = crate::vlie_command()
        .args(["mcp", "--root", "absent"])
        .current_dir(root.path())
        .output()
        .unwrap();
    assert_eq!(invalid.status.code(), Some(2));
    assert!(invalid.stdout.is_empty());
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("absent"));
}

#[test]
fn mcp_stdio_and_daemon_relay_preserve_frame_boundaries_and_limits() {
    let root = tempfile::tempdir().unwrap();
    let home = crate::daemon::Home::new();
    let version = "2026-07-28";
    for mut command in [crate::vlie_command(), home.vlie()] {
        let mut child = command
            .args(["mcp", "--root"])
            .arg(root.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stdin = child.stdin.take().unwrap();
        let frame = |id, method, mut params: Value| {
            params["_meta"]["io.modelcontextprotocol/protocolVersion"] = json!(version);
            params["_meta"]["io.modelcontextprotocol/clientCapabilities"] = json!({});
            json!({"jsonrpc":"2.0","id":id,"method":method,"params":params})
        };
        let first = frame(1, "server/discover", json!({})).to_string();
        let (prefix, suffix) = first.as_bytes().split_at(first.len() / 2);
        stdin.write_all(prefix).unwrap();
        stdin.write_all(suffix).unwrap();
        stdin.write_all(b"\r\n{invalid json\n").unwrap();
        // More than the protocol frame limit, crossing many daemon IPC chunks.
        stdin.write_all(&vec![b'x'; 1_048_577]).unwrap();
        stdin.write_all(b"\n").unwrap();
        let call = frame(
            2,
            "tools/call",
            json!({"name":"vlie_eval","arguments":{
            "script":"print(\"first\\nsecond\")\n42", "no_sync":true
        }, "_meta":{"io.modelcontextprotocol/logLevel":"info"}}),
        );
        let read = frame(3, "resources/read", json!({"uri":"vlie://api"}));
        writeln!(stdin, "{call}\n{read}").unwrap();
        let mut stdout = BufReader::new(child.stdout.take().unwrap());
        let mut replies = Vec::new();
        for _ in 0..5 {
            let mut line = String::new();
            assert!(stdout.read_line(&mut line).unwrap() > 0);
            assert!(line.ends_with('\n'));
            let reply: Value = serde_json::from_str(&line).unwrap();
            assert_eq!(reply["jsonrpc"], "2.0");
            replies.push(reply);
        }
        assert_eq!(replies[0]["id"], 1, "{replies:?}");
        assert_eq!(replies[0]["result"]["resultType"], "complete");
        assert_eq!(replies[1]["error"]["code"], -32700);
        assert_eq!(replies[2]["error"]["code"], -32000);
        assert!(replies[1..3].iter().all(|reply| reply.get("id").is_none()));
        assert!(
            replies.iter().all(|reply| reply.get("method").is_none()),
            "{replies:?}"
        );
        let response = replies.iter().position(|reply| reply["id"] == 2).unwrap();
        assert_eq!(replies[response]["result"]["content"][0]["text"], "42\n");
        let read = replies.iter().find(|reply| reply["id"] == 3).unwrap();
        assert_eq!(read["result"]["contents"][0]["uri"], "vlie://api");
        drop(stdin);
        let mut remaining = Vec::new();
        stdout.read_to_end(&mut remaining).unwrap();
        assert!(remaining.is_empty(), "{remaining:?}");
        let output = child.wait_with_output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("first\nsecond\n"),
            "{output:?}"
        );
    }
    assert_eq!(home.answered(), 1, "{}", home.log());
}

#[cfg(unix)]
#[test]
fn mcp_closed_stdout_reports_a_transport_failure() {
    let home = crate::daemon::Home::new();
    for mut command in [crate::vlie_command(), home.vlie()] {
        let mut child = command
            .arg("mcp")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        drop(child.stdout.take());
        writeln!(
            child.stdin.take().unwrap(),
            "{}",
            json!({
                "jsonrpc":"2.0", "id":1, "method":"tools/list",
                "params":{"_meta":{
                    "io.modelcontextprotocol/protocolVersion":"2026-07-28",
                    "io.modelcontextprotocol/clientCapabilities":{}
                }}
            })
        )
        .unwrap();
        let output = child.wait_with_output().unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(String::from_utf8_lossy(&output.stderr).contains("Broken pipe"));
    }
    assert_eq!(home.answered(), 1, "{}", home.log());
}
