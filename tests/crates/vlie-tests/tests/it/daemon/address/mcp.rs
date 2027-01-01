// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Confined MCP sessions launched from agent setup entries.

use super::mapped::scoped_listener;
use super::*;

#[test]
fn mapped_agent_mcp_entry() {
    use serde_json::{Value, json};
    use vlie_testsuite::McpClient;

    let host = Home::new();
    let project = project();
    let other = tempfile::tempdir().unwrap();
    let fixture = crate::agent_daemon::AgentFixture::new();
    let root = resolved(project.path());
    let client_root = resolved(&fixture.project());
    std::fs::write(root.join("K.kt"), "class K {").unwrap();
    std::fs::write(other.path().join("A.java"), "class Outside {}").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(other.path(), root.join("outside")).unwrap();
    let address = scoped_listener(&host, &root, other.path(), None);
    let mapping = format!("{}:{}", client_root.display(), root.display());
    let setup = fixture.run_agent(
        &["setup", "--agent", "cursor", "--yes"],
        &[("VLIE_DAEMON_ADDR", &address), ("VLIE_PATH_MAP", &mapping)],
    );
    assert!(setup.status.success(), "{setup:?}");
    let config: Value = serde_json::from_str(&fixture.read("home/.cursor/mcp.json")).unwrap();
    let entry = &config["mcpServers"]["vlie"];
    assert_eq!(entry["command"], "vlie");
    let client_home = Home::new();
    let mut command = client_home.vlie();
    command
        .current_dir(&client_root)
        .env("VLIE_DAEMON_TOKEN", TOKEN);
    for arg in entry["args"].as_array().unwrap() {
        command.arg(arg.as_str().unwrap());
    }
    for (name, value) in entry["env"].as_object().unwrap() {
        command.env(name, value.as_str().unwrap());
    }
    let script_stderr = tempfile::NamedTempFile::new().unwrap();
    let mut mcp =
        McpClient::launch_with_stderr(command, Stdio::from(script_stderr.reopen().unwrap()));
    mcp.send(Some(900), "server/discover", json!({}));
    let discovery = mcp.receive();
    assert_eq!(discovery["jsonrpc"], "2.0", "{discovery}");
    assert_eq!(discovery["id"], 900, "{discovery}");
    assert_eq!(
        discovery["result"]["supportedVersions"],
        json!(["2026-07-28", "2025-11-25"])
    );
    assert_eq!(discovery["result"]["cacheScope"], "private");
    assert_eq!(discovery["result"]["resultType"], "complete");
    for (id, uri) in [
        (901, "vlie://scripts/../../outside"),
        (902, "file:///outside/A.java"),
    ] {
        mcp.send(Some(id), "resources/read", json!({"uri":uri}));
        let refused = mcp.receive();
        assert_eq!(refused["id"], id, "{refused}");
        assert_eq!(refused["error"]["code"], -32602, "{refused}");
        assert!(refused.get("result").is_none());
    }
    let answer = mcp.eval(&json!({"script": "workspace.diagnostics()"}));
    assert_eq!(answer["isError"], false, "{answer}");
    let diagnostics = answer["structuredContent"]["diagnostics"]
        .as_array()
        .unwrap();
    assert!(
        diagnostics
            .iter()
            .any(|diagnostic| diagnostic["file"] == "B.java"),
        "{answer}"
    );
    assert!(
        diagnostics.iter().any(|diagnostic| diagnostic["message"]
            .as_str()
            .is_some_and(|message| names(message, &client_root))),
        "{answer}"
    );
    assert!(!names(&answer.to_string(), &root), "{answer}");
    let path = client_root.join("B.java");
    let script = r#"ARGS = {"file": arg.path(doc = "Source file")}
def main(args):
    return workspace.file(args.file).diagnostics()"#;
    let answer = mcp.eval(&json!({"script": script, "args": {"file": path}}));
    assert_eq!(answer["isError"], false, "{answer}");
    assert!(answer.to_string().contains("B.java"), "{answer}");
    let answer = mcp.eval(&json!({"script": script, "args": {"file": client_root.join("K.kt")}}));
    assert_eq!(answer["isError"], false, "{answer}");
    assert!(answer.to_string().contains("K.kt"), "{answer}");
    let refused =
        mcp.eval(&json!({"script": script, "args": {"file": other.path().join("A.java")}}));
    assert_eq!(refused["isError"], true, "{refused}");
    assert!(
        refused.to_string().contains("unmapped client path"),
        "{refused}"
    );
    let refused = mcp.eval(&json!({"script": r#"workspace.file("../outside.java")"#}));
    assert_eq!(refused["isError"], true, "{refused}");
    assert!(
        refused.to_string().contains("unmapped client path"),
        "{refused}"
    );
    #[cfg(unix)]
    {
        let refused = mcp
            .eval(&json!({"script": script, "args": {"file": client_root.join("outside/A.java")}}));
        assert_eq!(refused["isError"], true, "{refused}");
        assert!(
            refused.to_string().contains("outside the allowed roots"),
            "{refused}"
        );
    }
    let target = r#"ARGS = {"at": arg.target(doc = "Declaration")}
def main(args):
    return args.at.name"#;
    let answer = mcp.eval(&json!({"script": target, "args": {
        "at": format!("{}::A", client_root.join("A.java").display())
    }}));
    assert_eq!(answer["structuredContent"]["result"], "A", "{answer}");
    std::fs::write(root.join("B.java"), "class B {}\n").unwrap();
    let overlay = r#"ARGS = {"file": arg.string(doc = "Source file")}
def main(args):
    return workspace.diagnostics(overlays = [{"path": args.file, "text": "class B {"}])"#;
    let answer =
        mcp.eval(&json!({"script": overlay, "args": {"file": client_root.join("B.java")}}));
    assert_eq!(answer["isError"], false, "{answer}");
    assert!(
        answer["structuredContent"]["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["file"] == "B.java"
                && d["code"] == "J01004"
                && d["severity"] == "error"
                && d["text_source"] == "overlay"),
        "{answer}"
    );
    let answer = mcp.eval(&json!({"name": "deprecated-callers"}));
    assert_eq!(answer["isError"], false, "{answer}");
    assert!(answer["structuredContent"]["result"].is_array(), "{answer}");
    let log_script = "ARGS = {\"message\": arg.string(doc = \"Message\")}\ndef main(args):\n    print(args.message)\n    return args.message";
    mcp.send(Some(999), "tools/call", json!({"name":"vlie_eval", "arguments": {"script": log_script, "args": {"message": format!("`{}`", root.display())}}, "_meta": {"io.modelcontextprotocol/logLevel": "debug"}}));
    let reply = mcp.receive();
    assert!(reply.get("method").is_none(), "{reply}");
    assert_eq!(reply["id"], 999, "{reply}");
    assert_eq!(
        reply["result"]["structuredContent"]["result"],
        format!("`{}`", client_root.display()),
        "{reply}"
    );
    let refused = mcp.eval(&json!({"script": "1", "base": "HEAD"}));
    assert_eq!(refused["isError"], true, "{refused}");
    assert!(
        refused.to_string().contains("base is unavailable"),
        "{refused}"
    );
    let edit = r#"ARGS = {"file": arg.string(doc = "Source file"), "text": arg.string(doc = "Insertion")}
def main(args):
    tx.insert(args.file, 0, args.text)
    return 1"#;
    let insertion = format!("// preview {}\n", root.display());
    let preview = mcp.eval(&json!({"script": edit, "mode": "dry_run", "args": {
        "file": client_root.join("A.java"), "text": insertion,
    }}));
    assert_eq!(preview["isError"], false, "{preview}");
    assert!(
        preview["structuredContent"]["tx"]["diff"]
            .as_str()
            .unwrap()
            .contains(&format!("+// preview {}", root.display())),
        "{preview}"
    );
    assert_eq!(
        std::fs::read_to_string(root.join("A.java")).unwrap(),
        "class   A {}\n"
    );
    let refused = mcp.eval(&json!({"script": "1", "mode": "commit"}));
    assert_eq!(refused["isError"], true, "{refused}");
    assert!(
        refused.to_string().contains("commit is unavailable"),
        "{refused}"
    );
    let answer = mcp.eval(&json!({"script": "workspace.files().total"}));
    assert_eq!(answer["isError"], false, "{answer}");
    mcp.finish();
    let stderr = std::fs::read_to_string(script_stderr.path()).unwrap();
    assert!(
        stderr.contains(&format!("`{}`\n", client_root.display())),
        "{stderr}"
    );
    assert!(
        !stderr.contains(&format!("`{}`\n", root.display())),
        "{stderr}"
    );

    // The private relay refuses the connection before opening an MCP stream.
    let (_rejected, mut command) = client(&address, "incorrect token");
    let output = command.args(["mcp", "--root"]).arg(&root).output().unwrap();
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    let (_client, command) = client(&address, TOKEN);
    let mut mcp = McpClient::start(command, &root);
    let answer = mcp.eval(&json!({"script": script, "args": {"file": root.join("B.java")}}));
    assert_eq!(answer["isError"], false, "{answer}");
    let refused =
        mcp.eval(&json!({"script": script, "args": {"file": other.path().join("A.java")}}));
    assert_eq!(refused["isError"], true, "{refused}");
    assert!(
        refused.to_string().contains("outside the allowed roots"),
        "{refused}"
    );
    mcp.finish();
}

#[test]
fn mapped_mcp_transaction_targets() {
    use serde_json::json;
    use vlie_testsuite::McpClient;

    let host = Home::new();
    let project = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let container = tempfile::tempdir().unwrap();
    let root = resolved(project.path());
    let client_root = resolved(container.path());
    std::fs::write(root.join("A.java"), "class A { int f() { return 1; } }\n").unwrap();
    std::fs::write(
        root.join("K.kt"),
        "class K { fun greet(name: String): String = name }\n",
    )
    .unwrap();
    std::fs::write(other.path().join("A.java"), "class A {}\n").unwrap();
    let address = scoped_listener(&host, &root, other.path(), None);
    let (_client, mut command) = client(&address, TOKEN);
    command.env(
        "VLIE_PATH_MAP",
        format!("{}:{}", client_root.display(), root.display()),
    );
    let mut mcp = McpClient::start(command, &client_root);
    for (operation, target, added) in [
        ("tx.rename_symbol(args.at, 'Z')", "A.java::A", "class Z"),
        (
            "tx.change_signature(args.at, name = 'g')",
            "A.java:1:15",
            "int g()",
        ),
        (
            "tx.rename_symbol(args.at, 'Greeting')",
            "K.kt::K",
            "class Greeting",
        ),
        (
            "tx.add_parameter(args.at, 1, 'times: Int = 1')",
            "K.kt:1:15",
            "times: Int = 1",
        ),
    ] {
        let script = format!(
            "ARGS = {{'at': arg.string(doc = 'Target')}}\ndef main(args):\n    {operation}\n    return 1"
        );
        let call = |base: &Path| json!({"script": script, "mode": "dry_run", "args": {"at": format!("{}/{}", base.display(), target)}});
        let answer = mcp.eval(&call(&client_root));
        assert_eq!(answer["isError"], false, "{answer}");
        assert!(
            answer["structuredContent"]["tx"]["diff"]
                .as_str()
                .unwrap()
                .contains(added),
            "{answer}"
        );
        for outside in [&root, other.path()] {
            let refused = mcp.eval(&call(outside));
            assert_eq!(refused["isError"], true, "{refused}");
            assert!(
                refused.to_string().contains("unmapped client path"),
                "{refused}"
            );
        }
    }
    mcp.finish();
}
