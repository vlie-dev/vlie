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
    let root = project.path().canonicalize().unwrap();
    let client_root = fixture.project().canonicalize().unwrap();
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
    let mut mcp = McpClient::launch(command);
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
            .is_some_and(|message| message.contains(client_root.to_str().unwrap()))),
        "{answer}"
    );
    assert!(
        !answer.to_string().contains(root.to_str().unwrap()),
        "{answer}"
    );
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
    let overlay = r#"ARGS = {"file": arg.string(doc = "Source file")}
def main(args):
    return workspace.diagnostics(overlays = [{"path": args.file, "text": "class B {"}])"#;
    let answer =
        mcp.eval(&json!({"script": overlay, "args": {"file": client_root.join("B.java")}}));
    assert_eq!(answer["isError"], false, "{answer}");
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
