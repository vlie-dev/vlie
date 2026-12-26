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
    for args in [
        &["def", "p.Base"][..],
        &["def", "p.Child"],
        &["type-def", "p.Base#navigate884"],
        &["type-def", "p.Child#navigate884"],
        &["impls", "p.Base"],
        &["impls", "p.Base#navigate884"],
        &["refs", "p.Base#navigate884"],
        &["refs", "p.Child#navigate884"],
        &["hierarchy", "p.Base", "--type", "--in"],
        &["hierarchy", "p.Child", "--type", "--out"],
        &["hierarchy", "p.Base#navigate884", "--call", "--in"],
        &["hierarchy", "p.use", "--call", "--out"],
    ] {
        let output = query(root, args);
        let rows = results(&output);
        assert!(!rows.is_empty(), "{args:?}: {output:?}");
        for row in rows {
            let target = row["target"].as_str().expect("canonical target");
            let definition = results(&query(root, &["def", target]));
            if args[0] == "refs" {
                assert_eq!(definition[0]["target"], row["target"]);
            } else {
                assert_eq!(
                    definition.as_slice(),
                    std::slice::from_ref(&row),
                    "{target}"
                );
            }
        }
    }
    assert_eq!(
        query(root, &["def", "NoSuchDeclaration884"]).status.code(),
        Some(3)
    );
    assert_eq!(query(root, &["def", "p.Base#"]).status.code(), Some(2));
    assert!(results(&query(root, &["impls", "p.Child"])).is_empty());
    assert_eq!(
        results(&query(root, &["hierarchy", "p.use", "--call"])),
        results(&query(root, &["hierarchy", "p.use", "--call", "--out"]))
    );
    let ambiguous = query(root, &["def", "navigate884", "--limit", "1"]);
    assert_eq!(ambiguous.status.code(), Some(2), "{ambiguous:?}");
    let candidates: Vec<serde_json::Value> = String::from_utf8_lossy(&ambiguous.stdout)
        .lines()
        .map(|line| serde_json::from_str(line).expect("candidate"))
        .collect();
    assert_eq!(candidates.len(), 2);
    for candidate in candidates {
        let target = candidate["target"].as_str().expect("target");
        let definition = results(&query(root, &["def", target]));
        assert_eq!(definition, [candidate]);
    }
    let definition = results(&query(root, &["def", "p.Base"]));
    let position = format!(
        "{}:{}:{}",
        definition[0]["path"].as_str().expect("path"),
        definition[0]["line"],
        definition[0]["column"]
    );
    assert_eq!(results(&query(root, &["def", &position])), definition);
    assert_eq!(
        results(&query(root, &["def", "Base.java::Base"])),
        definition
    );
    let text = crate::vlie_command()
        .current_dir(root)
        .args(["def", "p.Base", "--no-sync"])
        .output()
        .expect("text definition");
    assert!(text.status.success());
    assert_eq!(
        String::from_utf8_lossy(&text.stdout).trim(),
        format!("{position} p.Base")
    );
    let references = results(&query(root, &["refs", "p.Base#navigate884"]));
    assert!(references.iter().any(|row| row["path"] == "Child.kt"));
    for flags in [&[][..], &["--call", "--type"], &["--call", "--in", "--out"]] {
        let mut args = vec!["hierarchy", "p.Base"];
        args.extend_from_slice(flags);
        assert_eq!(query(root, &args).status.code(), Some(2), "{flags:?}");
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
fn navigation_cli_implicit_construction_and_anonymous_implementations() {
    let dir = tempfile::tempdir().expect("workspace");
    let root = dir.path();
    std::fs::write(
        root.join("Base.java"),
        concat!(
            "package p; class Base {}\n",
            "class Use { Base named = new Base(); Base anonymous = new Base() {}; }\n",
        ),
    )
    .expect("Java source");
    std::fs::write(
        root.join("K.kt"),
        concat!(
            "package p\n",
            "class K\n",
            "fun create() = K()\n",
            "typealias Alias = Base\n",
            "fun anonymous() = object : Base() {}\n",
        ),
    )
    .expect("Kotlin source");
    for (target, path, line, needle) in [
        ("p.Base", "Base.java", 2, "new Base"),
        ("p.K", "K.kt", 3, "K()"),
    ] {
        let refs = results(&query(root, &["refs", target]));
        let source = std::fs::read_to_string(root.join(path)).expect("source");
        let text = source.lines().nth(line - 1).expect("construction line");
        for (start, _) in text.match_indices(needle) {
            let column = start + if target == "p.Base" { 5 } else { 1 };
            assert!(
                refs.iter().any(|row| row["path"] == path
                    && row["line"] == line
                    && row["column"] == column
                    && row["target"] == target),
                "{target} at {path}:{line}:{column}: {refs:?}"
            );
        }
    }
    let impls = results(&query(root, &["impls", "p.Base"]));
    assert_eq!(impls.len(), 2, "{impls:?}");
    for row in &impls {
        let target = row["target"].as_str().expect("target");
        assert_ne!(target, "p.Base");
        assert_eq!(
            results(&query(root, &["def", target])).as_slice(),
            std::slice::from_ref(row)
        );
    }
    assert_eq!(results(&query(root, &["impls", "p.Alias"])), impls);
    assert_eq!(
        results(&query(root, &["hierarchy", "p.Alias", "--type", "--in"])),
        impls
    );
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
