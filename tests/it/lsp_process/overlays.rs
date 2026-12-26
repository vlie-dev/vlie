// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Proposed-text check provenance with an attached editor.

use super::*;

/// REQ-0767: proposed text wins over editor buffers, and divergent disk
/// sources are identified in both retained and worker checks.
#[test]
fn daemon_overlay_check_reports_disk_provenance_for_editor_buffers() {
    let home = Home::new();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let proposal = "class A { static long value = 1; }";
    for (name, saved) in [
        ("A.java", "class A { static int value = 1; }"),
        ("B.java", "class B { int x = A.value; }"),
        ("C.java", "class C {}"),
    ] {
        std::fs::write(root.join(name), saved).unwrap();
    }
    std::fs::write(root.join("new.txt"), proposal).unwrap();
    let mut server = LspClient::start(home.vlie());
    server.initialize(&root, &Value::Null);
    server.receive_until(|message| {
        message["method"] == "$/logTrace"
            && message["params"]["message"] == "usage collection finished"
    });
    for (name, buffer) in [
        (
            "A.java",
            "class A { static byte value = 1; int n = \"s\"; }",
        ),
        ("B.java", "class B { long x = A.value; int n = \"s\"; }"),
        ("C.java", "class C {"),
    ] {
        let uri = file_uri(&root.join(name));
        server.send(&json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": {"textDocument": {"uri": uri, "languageId": "java", "version": 1, "text": buffer}}
        }));
        server.receive_until(|message| {
            message["method"] == "textDocument/publishDiagnostics"
                && message["params"]["uri"] == uri
                && message["params"]["diagnostics"]
                    .as_array()
                    .is_some_and(|items| !items.is_empty())
        });
    }
    for input in ["A.java=new.txt", "A.java=-"] {
        let mut command = home.vlie();
        command
            .current_dir(&root)
            .args([
                "check",
                "--quiet",
                "--no-sync",
                "--format",
                "json",
                "--overlay",
                input,
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command.spawn().unwrap();
        if input.ends_with("=-") {
            child
                .stdin
                .take()
                .unwrap()
                .write_all(proposal.as_bytes())
                .unwrap();
        }
        let output = child.wait_with_output().unwrap();
        assert_eq!(output.status.code(), Some(1), "{input}: {output:?}");
        let items: Vec<Value> = String::from_utf8_lossy(&output.stdout)
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert!(
            items.iter().any(|item| item["file"] == "B.java"
                && item["code"] == "J08002"
                && item["text_source"] == "disk"),
            "{items:?}"
        );
        assert!(
            !items.iter().any(|item| item.get("code").is_some()
                && (item["file"] == "A.java"
                    || item["file"] == "C.java"
                    || (item["file"] == "B.java" && item["code"] != "J08002"))),
            "{items:?}"
        );
        for (file, source) in [
            ("A.java", "overlay"),
            ("B.java", "disk"),
            ("C.java", "disk"),
        ] {
            let records: Vec<_> = items
                .iter()
                .filter(|item| item["file"] == file && item.get("code").is_none())
                .collect();
            assert_eq!(records.len(), 1, "{items:?}");
            assert_eq!(records[0]["text_source"], source, "{items:?}");
        }
    }
    server.send(&json!({"jsonrpc": "2.0", "id": 9, "method": "shutdown"}));
    server.receive_until(|message| message["id"] == 9);
    server.send(&json!({"jsonrpc": "2.0", "method": "exit"}));
    assert_eq!(server.exit_code(), 0);
}
