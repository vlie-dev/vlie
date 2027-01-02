// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::process::Output;

fn query(root: &std::path::Path, args: &[&str]) -> Output {
    crate::vlie_command()
        .current_dir(root)
        .args(["--format", "json"])
        .args(args)
        .arg("--no-sync")
        .output()
        .expect("navigation command")
}

fn results(output: &Output) -> Vec<serde_json::Value> {
    assert!(output.status.success(), "{output:?}");
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(|line| serde_json::from_str(line).expect("JSON result"))
        .collect()
}

#[test]
fn navigation_cli_mixed_workspace() {
    let dir = tempfile::tempdir().expect("workspace");
    let root = dir.path();
    std::fs::write(
        root.join("Base.java"),
        "package p; public interface Base { Base navigate884(); }",
    )
    .expect("Java source");
    std::fs::write(
        root.join("Child.kt"),
        concat!(
            "package p\n",
            "class Child : Base { override fun navigate884(): Base = this }\n",
            "fun use(b: Base): Base = b.navigate884()\n",
        ),
    )
    .expect("Kotlin source");
    // A library document path contains the installed standard library's
    // identity, so its round trip is checked against the actual resolver.
    let rows = results(&query(root, &["hierarchy", "p.Child", "--type", "--out"]));
    assert!(!rows.is_empty());
    for row in rows {
        let target = row["target"].as_str().expect("canonical target");
        let definition = results(&query(root, &["def", target]));
        assert_eq!(
            definition.as_slice(),
            std::slice::from_ref(&row),
            "{target}"
        );
    }
}

#[test]
fn navigation_cli_limits_and_daemon_parity() {
    let dir = tempfile::tempdir().expect("workspace");
    let root = dir.path();
    let mut source = String::from("package p; class Base {}\n");
    for i in 0..53 {
        use std::fmt::Write as _;
        writeln!(source, "class Child{i:02} extends Base {{}}").expect("source");
    }
    std::fs::write(root.join("Base.java"), source).expect("Java source");
    let args = ["impls", "p.Base"];
    let standalone = query(root, &args);
    assert_eq!(results(&standalone).len(), 50);
    assert!(
        String::from_utf8_lossy(&standalone.stderr).contains("3 more results in 1 file not shown")
    );
    assert_eq!(
        results(&query(root, &["impls", "p.Base", "--limit", "0"])).len(),
        53
    );
    let home = crate::daemon::Home::new();
    let daemon = home
        .vlie()
        .current_dir(root)
        .args(["--format", "json"])
        .args(args)
        .arg("--no-sync")
        .output()
        .expect("daemon command");
    assert_eq!(daemon.status, standalone.status, "{daemon:?}");
    assert_eq!(daemon.stdout, standalone.stdout);
    assert_eq!(daemon.stderr, standalone.stderr);
    assert_eq!(home.answered(), 1);
}

#[test]
fn navigation_cli_editor_disk_snapshot() {
    use serde_json::{Value, json};
    use vlie_testsuite::{LspClient, file_uri};
    let home = crate::daemon::Home::new();
    let dir = tempfile::tempdir().expect("workspace");
    let root = dir.path();
    let path = root.join("A.java");
    std::fs::write(&path, "package p; class Saved884 {}").expect("saved source");
    let standalone = query(root, &["def", "p.Saved884"]);
    assert_eq!(results(&standalone)[0]["target"], "p.Saved884");
    let mut editor = LspClient::start(home.vlie());
    editor.initialize(root, &Value::Null);
    editor.receive_until(|message| {
        message["method"] == "$/logTrace"
            && message["params"]["message"] == "usage collection finished"
    });
    let uri = file_uri(&path);
    editor.send(&json!({
        "jsonrpc": "2.0", "method": "textDocument/didOpen",
        "params": {"textDocument": {"uri": uri, "languageId": "java", "version": 1,
            "text": "package p; class Unsaved884 {"}}
    }));
    editor.receive_until(|message| {
        message["method"] == "textDocument/publishDiagnostics"
            && message["params"]["uri"] == uri
            && message["params"]["diagnostics"]
                .as_array()
                .is_some_and(|items| !items.is_empty())
    });
    for _ in 0..2 {
        let output = home
            .vlie()
            .current_dir(root)
            .args(["def", "p.Saved884", "--no-sync", "--format", "json"])
            .output()
            .expect("attached navigation");
        assert_eq!(output.status, standalone.status, "{output:?}");
        assert_eq!(output.stdout, standalone.stdout);
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("A.java: text_source=disk"),
            "{output:?}"
        );
    }
    editor.send(&json!({"jsonrpc": "2.0", "id": 9, "method": "shutdown"}));
    editor.receive_until(|message| message["id"] == 9);
    editor.send(&json!({"jsonrpc": "2.0", "method": "exit"}));
    assert_eq!(editor.exit_code(), 0);
}
