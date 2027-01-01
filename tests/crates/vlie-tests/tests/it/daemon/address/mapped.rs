// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Integration coverage for mapped and confined daemon attachments.

use super::*;

/// Start a listener admitting root A and root B globally but scoping the bearer token to A.
pub(super) fn scoped_listener(
    host: &Home,
    root_a: &Path,
    root_b: &Path,
    library: Option<&Path>,
) -> String {
    let address = unused_address();
    let mut command = host.vlie();
    command
        .env("VLIE_DAEMON_TOKEN", TOKEN)
        .args(["daemon", "start", "--listen", &address, "--allow-root"])
        .arg(root_a)
        .arg("--allow-root")
        .arg(root_b)
        .arg("--token-root")
        .arg(root_a);
    if let Some(library) = library {
        command.arg("--allow-library-root").arg(library);
    }
    let started = command.output().expect("the daemon starts");
    assert!(started.status.success(), "{started:?}\n{}", host.log());
    address
}

/// The two clients see different directory names. The daemon analyzes files only at its mapped
/// root, writes CLI output to a mapped target, and refuses a token's attachment to another root.
#[test]
fn mapped_check_and_scoped_token() {
    let host = Home::new();
    let project_a = project();
    let project_b = project();
    let container = tempfile::tempdir().unwrap();
    let client_root = resolved(container.path());
    let root_a = resolved(project_a.path());
    let root_b = resolved(project_b.path());
    let address = scoped_listener(&host, &root_a, &root_b, None);
    let mapping = |root: &Path| format!("{}:{}", client_root.display(), root.display());
    let (_client, mut check) = client(&address, TOKEN);
    let checked = check
        .current_dir(&client_root)
        .env("VLIE_PATH_MAP", mapping(&root_a))
        .args(["check", "--quiet", "--format", "json", "--file", "B.java"])
        .output()
        .unwrap();
    assert_eq!(
        checked.status.code(),
        Some(1),
        "{checked:?}\n{}",
        host.log()
    );
    let output = String::from_utf8_lossy(&checked.stdout);
    assert!(output.contains("B.java"));
    let diagnostics: Vec<serde_json::Value> = output
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert!(
        diagnostics.iter().any(|diagnostic| diagnostic["message"]
            .as_str()
            .is_some_and(|message| names(message, &client_root))),
        "{output}"
    );
    assert!(!names(&output, &root_a), "{output}");
    let (_client, mut command) = client(&address, TOKEN);
    let checked = command
        .current_dir(&client_root)
        .env("VLIE_PATH_MAP", mapping(&root_b))
        .args([
            "--path-map",
            &mapping(&root_a),
            "check",
            "--quiet",
            "--format",
            "json",
            "--output",
            "diagnostics.json",
        ])
        .output()
        .unwrap();
    assert_eq!(checked.status.code(), Some(1), "{checked:?}");
    let saved = std::fs::read_to_string(root_a.join("diagnostics.json")).unwrap();
    assert!(!client_root.join("diagnostics.json").exists());
    assert!(
        saved
            .lines()
            .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
            .any(|diagnostic| diagnostic["message"]
                .as_str()
                .is_some_and(|message| names(message, &client_root))),
        "{saved}"
    );
    // REQ-3221: read the mapped report using the same client-side message
    // spelling that was written to it.
    let (_client, mut command) = client(&address, TOKEN);
    let suppressed = command
        .current_dir(&client_root)
        .env("VLIE_PATH_MAP", mapping(&root_a))
        .args([
            "check",
            "--quiet",
            "--format",
            "json",
            "--baseline",
            "diagnostics.json",
        ])
        .output()
        .unwrap();
    assert_eq!(suppressed.status.code(), Some(0), "{suppressed:?}");
    assert!(suppressed.stdout.is_empty(), "{suppressed:?}");
    let (_client, mut command) = client(&address, TOKEN);
    let refused = command
        .current_dir(&client_root)
        .env("VLIE_PATH_MAP", mapping(&root_b))
        .args(["check", "--quiet"])
        .output()
        .unwrap();
    assert_eq!(refused.status.code(), Some(2), "{refused:?}");
    assert!(
        stderr(&refused).contains("outside the allowed roots"),
        "{refused:?}"
    );
    assert!(refused.stdout.is_empty());
}

#[test]
fn mapped_overlay_accepts_files_and_stdin_and_confines_targets() {
    use std::io::Write as _;
    let host = Home::new();
    let project = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let container = tempfile::tempdir().unwrap();
    let root = resolved(project.path());
    let client_root = resolved(container.path());
    let original = "class A {}";
    let proposal = "class A { int n = \"s\"; }";
    std::fs::write(root.join("A.java"), original).unwrap();
    std::fs::write(root.join("new.txt"), proposal).unwrap();
    let address = scoped_listener(&host, &root, other.path(), None);
    let mapping = format!("{}:{}", client_root.display(), root.display());
    for (argument, status) in [
        ("A.java=new.txt", 1),
        ("A.java=-", 1),
        ("../A.java=new.txt", 2),
    ] {
        let (_client, mut command) = client(&address, TOKEN);
        command
            .current_dir(&client_root)
            .env("VLIE_PATH_MAP", &mapping)
            .args([
                "check",
                "--quiet",
                "--format",
                "json",
                "--overlay",
                argument,
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command.spawn().unwrap();
        if argument.ends_with("=-") {
            child
                .stdin
                .take()
                .unwrap()
                .write_all(proposal.as_bytes())
                .unwrap();
        }
        let output = child.wait_with_output().unwrap();
        assert_eq!(output.status.code(), Some(status), "{argument}: {output:?}");
        if status == 1 {
            let items: Vec<serde_json::Value> = String::from_utf8_lossy(&output.stdout)
                .lines()
                .map(|line| serde_json::from_str(line).unwrap())
                .collect();
            assert!(
                items.iter().any(|item| item["file"] == "A.java"
                    && item["code"] == "J08001"
                    && item["text_source"] == "overlay"),
                "{items:?}"
            );
        }
    }
    assert_eq!(
        std::fs::read_to_string(root.join("A.java")).unwrap(),
        original
    );
}

/// Confinement checks the resolved target of every explicit path and every workspace mapping.
#[cfg(unix)]
#[test]
fn mapped_check_refuses_an_outside_file_and_symlink() {
    let host = Home::new();
    let project_a = project();
    let project_b = project();
    let root_a = resolved(project_a.path());
    let root_b = resolved(project_b.path());
    let address = scoped_listener(&host, &root_a, &root_b, None);
    let container = tempfile::tempdir().unwrap();
    let client_root = resolved(container.path());
    let mapping = format!("{}:{}", client_root.display(), root_a.display());
    std::os::unix::fs::symlink(&root_b, root_a.join("outside")).unwrap();
    for flag in ["--file", "--baseline"] {
        for target in [root_b.join("B.java"), client_root.join("outside/B.java")] {
            let (_client, mut command) = client(&address, TOKEN);
            let refused = command
                .current_dir(&client_root)
                .env("VLIE_PATH_MAP", &mapping)
                .args(["check", "--quiet", flag])
                .arg(target)
                .output()
                .unwrap();
            assert_eq!(refused.status.code(), Some(2), "{refused:?}");
            assert!(refused.stdout.is_empty());
            assert!(stderr(&refused).contains("refused"), "{refused:?}");
        }
    }
}

/// Diagnostics, definitions and workspace edits all use the file URIs of the client's workspace.
#[test]
fn mapped_lsp_diagnostics_definitions_and_edits() {
    use serde_json::{Value, json};
    use vlie_testsuite::{LspClient, file_uri};

    let host = Home::new();
    let project_a = tempfile::tempdir().unwrap();
    let project_b = tempfile::tempdir().unwrap();
    let root = resolved(project_a.path());
    let container = tempfile::tempdir().unwrap();
    let client_root = resolved(container.path());
    for (name, text) in [
        ("A.java", "class A {}\n"),
        ("B.java", "class B { A value; }\n"),
        ("K.kt", "class K { val a: A? = null }\n"),
        ("Broken.java", "class Broken {"),
        ("Broken.kt", "class BrokenK {"),
    ] {
        std::fs::write(root.join(name), text).unwrap();
    }
    let address = scoped_listener(&host, &root, project_b.path(), None);
    let (container_home, _) = client(&address, TOKEN);
    let mapping = format!("{}:{}", client_root.display(), root.display());
    let mut query = container_home.vlie();
    let result = query.current_dir(&client_root).env("VLIE_DAEMON_ADDR", &address)
        .env("VLIE_DAEMON_TOKEN", TOKEN).env("VLIE_PATH_MAP", &mapping)
        .args(["eval", "d = workspace.file('B.java').resolve((1, 11))[0]\nr = rename_preview(d, 'Renamed')\n[d.location.path, [e.location.path for e in r.edits]]"])
        .output().unwrap();
    assert!(result.status.success(), "{result:?}");
    let result: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(result[0], "A.java");
    assert!(
        result[1]
            .as_array()
            .unwrap()
            .iter()
            .any(|path| path == "B.java")
    );
    assert!(
        result[1]
            .as_array()
            .unwrap()
            .iter()
            .any(|path| path == "K.kt")
    );
    let mut server = LspClient::start({
        let mut command = container_home.vlie();
        command
            .current_dir(&client_root)
            .env("VLIE_DAEMON_ADDR", &address)
            .env("VLIE_DAEMON_TOKEN", TOKEN)
            .arg("--path-map")
            .arg(&mapping);
        command
    });
    server.initialize(&client_root, &Value::Null);
    server.receive_until(|message| {
        message["method"] == "$/logTrace"
            && message["params"]["message"] == "usage collection finished"
    });
    for (name, language, text) in [
        ("Broken.java", "java", "class Broken {"),
        ("Broken.kt", "kotlin", "class BrokenK {"),
    ] {
        let uri = file_uri(&client_root.join(name));
        server.send(&json!({"jsonrpc": "2.0", "method": "textDocument/didOpen", "params": {"textDocument": {"uri": uri, "languageId": language, "version": 1, "text": text}}}));
        // Each newly opened file starts its own usage collection, whose completion can
        // change the database revision and cancel a concurrent rename with ContentModified.
        let mut diagnostics = false;
        let mut usages = false;
        server.receive_until(|message| {
            diagnostics |= message["method"] == "textDocument/publishDiagnostics"
                && message["params"]["uri"] == uri
                && message["params"]["diagnostics"]
                    .as_array()
                    .is_some_and(|items| !items.is_empty());
            usages |= message["method"] == "$/logTrace"
                && message["params"]["message"] == "usage collection finished";
            diagnostics && usages
        });
    }
    let destination = file_uri(&client_root.join("A.java"));
    for (id, name, character) in [(2, "B.java", 10), (3, "K.kt", 17)] {
        let uri = file_uri(&client_root.join(name));
        server.send(&json!({"jsonrpc": "2.0", "id": id, "method": "textDocument/definition", "params": {"textDocument": {"uri": uri}, "position": {"line": 0, "character": character}}}));
        let answer = server.receive_until(|message| message["id"] == id);
        assert!(
            answer["result"].to_string().contains(&destination),
            "{answer}"
        );
    }
    server.send(&json!({"jsonrpc": "2.0", "id": 4, "method": "textDocument/rename", "params": {"textDocument": {"uri": destination}, "position": {"line": 0, "character": 6}, "newName": "Renamed"}}));
    let answer = server.receive_until(|message| message["id"] == 4);
    let result = answer["result"].to_string();
    assert!(result.contains(&destination), "{answer}");
    assert!(
        result.contains(&file_uri(&client_root.join("B.java"))),
        "{answer}"
    );
    assert!(
        result.contains(&file_uri(&client_root.join("K.kt"))),
        "{answer}"
    );
    assert!(!result.contains(&file_uri(&root)), "{answer}");
    server.send(&json!({"jsonrpc": "2.0", "id": 5, "method": "shutdown"}));
    server.receive_until(|message| message["id"] == 5);
    server.send(&json!({"jsonrpc": "2.0", "method": "exit"}));
    assert_eq!(server.exit_code(), 0);
}

/// The daemon resolves a container-written model's absolute source root and mapped cache jar.
#[test]
fn mapped_project_model_resolves_its_classpath() {
    let host = Home::new();
    let project_a = tempfile::tempdir().unwrap();
    let project_b = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let client = tempfile::tempdir().unwrap();
    let client_cache = tempfile::tempdir().unwrap();
    let root = resolved(project_a.path());
    let cache_root = resolved(cache.path());
    let client_root = resolved(client.path());
    let client_cache_root = resolved(client_cache.path());
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::create_dir_all(root.join(".vlie")).unwrap();
    std::fs::write(
        root.join("src/A.java"),
        "import external.Service; class A { Service field; }\n",
    )
    .unwrap();
    crate::script_cli::write_jar(
        &cache_root.join("service.jar"),
        &[("external/Service", None)],
    );
    let model = serde_json::json!({"version": 3,
        "model_features": vlie_sync_dispatch::MODEL_FEATURES,
        "build_files": {},
        "modules": [{"id": "main", "source_roots": [{"path": client_root.join("src"), "kind": "source", "language": "java"}], "dependencies": [{"id": "external:service:1", "group": "external", "artifact": "service", "version": "1", "path": client_cache_root.join("service.jar"), "scope": "compile"}]}]});
    std::fs::write(root.join(".vlie/project.json"), model.to_string()).unwrap();
    let address = scoped_listener(&host, &root, project_b.path(), Some(&cache_root));
    let mapping = format!(
        "{}:{};{}:{}",
        client_root.display(),
        root.display(),
        client_cache_root.display(),
        cache_root.display()
    );
    let (_client, mut command) = self::client(&address, TOKEN);
    let checked = command
        .current_dir(&client_root)
        .env("VLIE_PATH_MAP", &mapping)
        .args(["check", "--quiet", "--format", "json"])
        .output()
        .unwrap();
    assert!(checked.status.success(), "{checked:?}\n{}", host.log());
    assert!(!stderr(&checked).contains("JAR not found"), "{checked:?}");

    // Without textDocumentContent the client cannot open a host-cache library copy. The
    // navigation request must omit it, and the same session must still answer shutdown.
    use serde_json::{Value, json};
    use vlie_testsuite::{LspClient, file_uri};
    let (container_home, _) = self::client(&address, TOKEN);
    let mut server = LspClient::start({
        let mut command = container_home.vlie();
        command
            .current_dir(&client_root)
            .env("VLIE_DAEMON_ADDR", &address)
            .env("VLIE_DAEMON_TOKEN", TOKEN)
            .env("VLIE_PATH_MAP", &mapping);
        command
    });
    server.initialize(&client_root, &Value::Null);
    server.receive_until(|message| {
        message["method"] == "$/logTrace"
            && message["params"]["message"] == "usage collection finished"
    });
    let text = std::fs::read_to_string(root.join("src/A.java")).unwrap();
    let character = text.rfind("Service").unwrap();
    let uri = file_uri(&client_root.join("src/A.java"));
    for (id, method) in [
        (2, "textDocument/definition"),
        (3, "textDocument/declaration"),
        (4, "textDocument/prepareTypeHierarchy"),
    ] {
        server.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": {"textDocument": {"uri": uri}, "position": {"line": 0, "character": character}}}));
        let answer = server.receive_until(|message| message["id"] == id);
        assert!(answer.get("error").is_none(), "{answer}");
        assert!(
            answer["result"].is_null() || answer["result"].as_array().is_some_and(Vec::is_empty),
            "{answer}"
        );
    }
    server.send(&json!({"jsonrpc": "2.0", "id": 5, "method": "textDocument/references", "params": {"textDocument": {"uri": uri}, "position": {"line": 0, "character": character}, "context": {"includeDeclaration": true}}}));
    let answer = server.receive_until(|message| message["id"] == 5);
    let locations = answer["result"]
        .as_array()
        .unwrap_or_else(|| panic!("{answer}"));
    assert!(!locations.is_empty(), "{answer}");
    assert!(
        locations.iter().all(|location| location["uri"] == uri),
        "{answer}"
    );
    server.send(&json!({"jsonrpc": "2.0", "id": 6, "method": "shutdown"}));
    server.receive_until(|message| message["id"] == 6);
    server.send(&json!({"jsonrpc": "2.0", "method": "exit"}));
    assert_eq!(server.exit_code(), 0);
    let mut invalid = model;
    invalid["modules"][0]["dependencies"][0]["path"] =
        serde_json::json!(project_b.path().join("service.jar"));
    std::fs::write(root.join(".vlie/project.json"), invalid.to_string()).unwrap();
    let (_client, mut command) = self::client(&address, TOKEN);
    let refused = command
        .current_dir(&client_root)
        .env("VLIE_PATH_MAP", mapping)
        .args(["check", "--quiet"])
        .output()
        .unwrap();
    assert_eq!(refused.status.code(), Some(2), "{refused:?}");
    assert!(
        stderr(&refused).contains("unmapped client path"),
        "{refused:?}"
    );
}

#[test]
fn mapped_cli_diagnostic_code_actions_use_client_uris_in_stdout_and_files() {
    use serde_json::Value;
    use vlie_testsuite::file_uri;

    let host = Home::new();
    let project = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let container = tempfile::tempdir().unwrap();
    let root = resolved(project.path());
    let client_root = resolved(container.path());
    std::fs::create_dir_all(root.join("p")).unwrap();
    std::fs::write(
        root.join("p/Single.java"),
        "package p;\npublic class Single {}\n",
    )
    .unwrap();
    std::fs::write(root.join("A.java"), "class A { Single s; }\n").unwrap();
    std::fs::create_dir_all(root.join(".vlie")).unwrap();
    std::fs::write(root.join(".vlie/project.json"), serde_json::json!({
        "version": 3,
        "model_features": vlie_sync_dispatch::MODEL_FEATURES,
        "build_files": {},
        "modules": [{"id": ":app", "path": ".", "source_roots": [{"path": ".", "kind": "source", "language": "java"}], "dependencies": []}]
    }).to_string()).unwrap();
    let address = scoped_listener(&host, &root, other.path(), None);
    let mapping = format!("{}:{}", client_root.display(), root.display());
    let expected = file_uri(&client_root.join("A.java"));
    let daemon_uri = file_uri(&root.join("A.java"));
    let run = |file: bool| {
        let (_client, mut command) = client(&address, TOKEN);
        command
            .current_dir(&client_root)
            .env("VLIE_PATH_MAP", &mapping)
            .args(["check", "--quiet", "--format", "json"]);
        if file {
            command.args(["--output", "diagnostics.json"]);
        }
        let output = command.output().unwrap();
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        if file {
            std::fs::read_to_string(root.join("diagnostics.json")).unwrap()
        } else {
            String::from_utf8(output.stdout).unwrap()
        }
    };
    for file in [false, true] {
        let output = run(file);
        let fix = output
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .flat_map(|diagnostic| {
                diagnostic["codeActions"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default()
            })
            .find(|fix| fix["title"] == "Import 'p.Single'")
            .unwrap_or_else(|| panic!("missing fix: {output}"));
        let changes = fix["edit"]["changes"].as_object().unwrap();
        assert!(changes.contains_key(&expected), "{fix}");
        assert!(!changes.contains_key(&daemon_uri), "{fix}");
        assert!(
            changes[&expected]
                .as_array()
                .unwrap()
                .iter()
                .any(|edit| edit["newText"]
                    .as_str()
                    .unwrap()
                    .contains("import p.Single;")),
            "{fix}"
        );
    }
}

#[test]
fn mapped_formatter_keeps_project_lookup_inside_root_and_refuses_git() {
    let host = Home::new();
    let parent = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let container = tempfile::tempdir().unwrap();
    let parent = resolved(parent.path());
    let root = parent.join("child");
    std::fs::create_dir(&root).unwrap();
    std::fs::create_dir(parent.join(".vlie")).unwrap();
    std::fs::write(parent.join(".vlie/project.json"), "invalid outside model").unwrap();
    std::fs::write(root.join("A.java"), "class A{}\n").unwrap();
    let client_root = resolved(container.path());
    let mapping = format!("{}:{}", client_root.display(), root.display());
    let address = scoped_listener(&host, &root, other.path(), None);
    let (_client, mut command) = client(&address, TOKEN);
    let formatted = command
        .current_dir(&client_root)
        .env("VLIE_PATH_MAP", &mapping)
        .args(["fmt", "--organize-imports", "A.java"])
        .output()
        .unwrap();
    assert!(formatted.status.success(), "{formatted:?}");
    assert!(
        !stderr(&formatted).contains("outside the allowed roots"),
        "{formatted:?}"
    );
    assert!(
        !stderr(&formatted).contains("invalid outside model"),
        "{formatted:?}"
    );
    assert_eq!(
        std::fs::read_to_string(root.join("A.java")).unwrap(),
        "class A {}\n"
    );
    let (_client, mut command) = client(&address, TOKEN);
    let refused = command
        .current_dir(&client_root)
        .env("VLIE_PATH_MAP", mapping)
        .args(["fmt", "--changed-since", "HEAD"])
        .output()
        .unwrap();
    assert_eq!(refused.status.code(), Some(2), "{refused:?}");
    assert!(
        stderr(&refused).contains("--changed-since is unavailable in a confined attachment"),
        "{refused:?}"
    );
}

#[test]
fn explicit_path_map_requires_a_forwarded_command() {
    let home = Home::new();
    let workspace = project();
    let mapping = format!(
        "{}:{}",
        workspace.path().display(),
        workspace.path().display()
    );
    let mut opted_out = home.vlie();
    opted_out
        .env("VLIE_NO_DAEMON", "1")
        .current_dir(workspace.path());
    let refused = opted_out
        .args(["--path-map", &mapping, "check"])
        .output()
        .unwrap();
    assert_eq!(refused.status.code(), Some(2), "{refused:?}");
    assert!(
        stderr(&refused).contains("--path-map requires a daemon-forwarded command"),
        "{refused:?}"
    );
    for command in ["doctor", "init"] {
        let refused = home
            .vlie()
            .current_dir(workspace.path())
            .stdin(Stdio::null())
            .args(["--path-map", &mapping, command])
            .output()
            .unwrap();
        assert_eq!(refused.status.code(), Some(2), "{refused:?}");
        assert!(
            stderr(&refused).contains("--path-map requires a daemon-forwarded command"),
            "{refused:?}"
        );
    }
    // A mapped MCP session also accepts clean input EOF.
    let closed = home
        .vlie()
        .current_dir(workspace.path())
        .stdin(Stdio::null())
        .args(["--path-map", &mapping, "mcp"])
        .output()
        .unwrap();
    assert!(closed.status.success(), "{closed:?}");
}

#[test]
fn mapped_lsp_refuses_unmapped_and_symlink_uris() {
    use serde_json::{Value, json};
    use vlie_testsuite::{LspClient, file_uri};

    let host = Home::new();
    let project_a = project();
    let project_b = project();
    let container = tempfile::tempdir().unwrap();
    let root = resolved(project_a.path());
    let other = resolved(project_b.path());
    let client_root = resolved(container.path());
    let address = scoped_listener(&host, &root, &other, None);
    let mapping = format!("{}:{}", client_root.display(), root.display());
    let targets = vec![other.join("A.java")];
    #[cfg(unix)]
    let targets = {
        std::os::unix::fs::symlink(&other, root.join("outside")).unwrap();
        let mut targets = targets;
        targets.push(client_root.join("outside/A.java"));
        targets
    };
    let (container_home, _) = client(&address, TOKEN);
    for target in targets {
        let mut server = LspClient::start({
            let mut command = container_home.vlie();
            command
                .current_dir(&client_root)
                .env("VLIE_DAEMON_ADDR", &address)
                .env("VLIE_DAEMON_TOKEN", TOKEN)
                .env("VLIE_PATH_MAP", &mapping);
            command
        });
        server.initialize(&client_root, &Value::Null);
        server.send(&json!({"jsonrpc": "2.0", "id": 2, "method": "textDocument/definition", "params": {"textDocument": {"uri": file_uri(&target)}, "position": {"line": 0, "character": 0}}}));
        assert_eq!(server.exit_code(), 1, "{}", target.display());
    }
}

/// REQ-9810: a mapped session answers an invalid message as a direct one does,
/// also one that only the path translator can tell is invalid, and goes on.
#[test]
fn mapped_lsp_answers_invalid_messages() {
    use serde_json::{Value, json};
    use vlie_testsuite::LspClient;

    let host = Home::new();
    let workspace = project();
    let other = project();
    let container = tempfile::tempdir().unwrap();
    let root = resolved(workspace.path());
    let client_root = resolved(container.path());
    let address = scoped_listener(&host, &root, &resolved(other.path()), None);
    let mapping = format!("{}:{}", client_root.display(), root.display());
    let (container_home, _) = client(&address, TOKEN);
    let mut server = LspClient::start({
        let mut command = container_home.vlie();
        command
            .current_dir(&client_root)
            .env("VLIE_DAEMON_ADDR", &address)
            .env("VLIE_DAEMON_TOKEN", TOKEN)
            .env("VLIE_PATH_MAP", &mapping);
        command
    });
    server.initialize(&client_root, &Value::Null);
    let deep = format!(
        r#"{{"jsonrpc":"2.0","id":7,"method":"m","params":{{"a":{}{}}}}}"#,
        "[".repeat(200),
        "]".repeat(200)
    );
    let invalid = [
        ("{", -32700, Value::Null),
        (r#"{"id":7,"method":"m"}"#, -32600, json!(7)),
        ("[]", -32600, Value::Null),
        (&deep, -32600, json!(7)),
    ];
    for (body, code, id) in invalid {
        server.send_bytes(format!("Content-Length: {}\r\n\r\n{body}", body.len()).as_bytes());
        server.send(&json!({"jsonrpc": "2.0", "id": "next", "method": "vlie/next"}));
        // The translator answers beside the server, so either answer can be first.
        let mut answers =
            [(); 2].map(|()| server.receive_until(|message| message["method"].is_null()));
        if answers[0]["id"] == "next" {
            answers.swap(0, 1);
        }
        let [answer, next] = answers;
        assert_eq!(answer["error"]["code"], code, "{answer}");
        assert_eq!(answer.get("id"), Some(&id), "{answer}");
        assert_eq!(next["id"], "next", "{next}");
    }
    server.send(&json!({"jsonrpc": "2.0", "id": 9, "method": "shutdown"}));
    server.receive_until(|message| message["method"].is_null() && message["id"] == 9);
    server.send(&json!({"jsonrpc": "2.0", "method": "exit"}));
    assert_eq!(server.exit_code(), 0);
}

/// REQ-9810: an answer that only the path translator can tell is invalid still
/// ends the server's request it names, so the server doesn't wait for another.
#[test]
fn mapped_lsp_invalid_answer_ends_the_request_of_the_server() {
    use serde_json::{Value, json};
    use vlie_testsuite::LspClient;

    let host = Home::new();
    let workspace = project();
    let other = project();
    let container = tempfile::tempdir().unwrap();
    let root = resolved(workspace.path());
    let client_root = resolved(container.path());
    let address = scoped_listener(&host, &root, &resolved(other.path()), None);
    let mapping = format!("{}:{}", client_root.display(), root.display());
    let (container_home, _) = client(&address, TOKEN);
    let mut server = LspClient::start({
        let mut command = container_home.vlie();
        command
            .current_dir(&client_root)
            .env("VLIE_DAEMON_ADDR", &address)
            .env("VLIE_DAEMON_TOKEN", TOKEN)
            .env("VLIE_PATH_MAP", &mapping);
        command
    });
    let capabilities = json!({"workspace": {"configuration": true}});
    server.initialize_with_capabilities(&client_root, &Value::Null, &capabilities);
    let asked = server.receive_until(|message| message["method"] == "workspace/configuration");
    let (id, open, close) = (&asked["id"], "[".repeat(200), "]".repeat(200));
    let body = format!(r#"{{"jsonrpc":"2.0","id":{id},"result":{open}{close}}}"#);
    server.send_bytes(format!("Content-Length: {}\r\n\r\n{body}", body.len()).as_bytes());
    // The workspace opens without the settings, which can be before the answer arrives.
    let (mut answered, mut opened) = (false, false);
    server.receive_until(|message| {
        if message["method"].is_null() {
            assert_eq!(message["error"]["code"], -32600, "{message}");
            assert_eq!(message.get("id"), Some(&Value::Null), "{message}");
            answered = true;
        }
        opened |= message["method"] == "$/logTrace"
            && message["params"]["message"] == "usage collection finished";
        answered && opened
    });
    server.send(&json!({"jsonrpc": "2.0", "id": 9, "method": "shutdown"}));
    server.receive_until(|message| message["method"].is_null() && message["id"] == 9);
    server.send(&json!({"jsonrpc": "2.0", "method": "exit"}));
    assert_eq!(server.exit_code(), 0);
}

#[test]
fn mapped_lsp_invalid_model_exits_one() {
    use vlie_testsuite::LspClient;
    let host = Home::new();
    let workspace = project();
    let other = project();
    let container = tempfile::tempdir().unwrap();
    let root = resolved(workspace.path());
    let client_root = resolved(container.path());
    std::fs::create_dir(root.join(".vlie")).unwrap();
    std::fs::write(root.join(".vlie/project.json"), "invalid model").unwrap();
    let address = scoped_listener(&host, &root, other.path(), None);
    let mapping = format!("{}:{}", client_root.display(), root.display());
    let (container_home, _) = client(&address, TOKEN);
    let mut server = LspClient::start({
        let mut command = container_home.vlie();
        command
            .current_dir(&client_root)
            .env("VLIE_DAEMON_ADDR", &address)
            .env("VLIE_DAEMON_TOKEN", TOKEN)
            .env("VLIE_PATH_MAP", &mapping);
        command
    });
    assert_eq!(server.exit_code(), 1);
}

#[test]
fn mapped_navigation_translates_and_confines_targets() {
    let host = Home::new();
    let project_a = project();
    let project_b = project();
    let container = tempfile::tempdir().unwrap();
    let client_root = resolved(container.path());
    let root_a = resolved(project_a.path());
    let root_b = resolved(project_b.path());
    let address = scoped_listener(&host, &root_a, &root_b, None);
    let mapping = format!("{}:{}", client_root.display(), root_a.display());
    let run = |target: &str| {
        let (_client, mut command) = client(&address, TOKEN);
        command
            .current_dir(&client_root)
            .env("VLIE_PATH_MAP", &mapping)
            .args(["def", target, "--format", "json"])
            .output()
            .expect("mapped navigation")
    };
    let expected = run("A.java::A");
    assert!(expected.status.success(), "{expected:?}");
    for target in [
        format!("{}::A", client_root.join("A.java").display()),
        format!("{}:1:9", client_root.join("A.java").display()),
        "A.java::A".to_owned(),
    ] {
        let output = run(&target);
        assert_eq!(output.status, expected.status, "{target}: {output:?}");
        assert_eq!(output.stdout, expected.stdout, "{target}");
    }
    let outside = run(&format!("{}::A", root_b.join("A.java").display()));
    assert_eq!(outside.status.code(), Some(2), "{outside:?}");
    assert!(outside.stdout.is_empty(), "{outside:?}");

    let inspect = |args: &[&str]| {
        let (_client, mut command) = client(&address, TOKEN);
        command
            .current_dir(&client_root)
            .env("VLIE_PATH_MAP", &mapping)
            .args(args)
            .output()
            .expect("mapped inspection")
    };
    let source = client_root.join("A.java").display().to_string();
    for args in [
        &["outline", source.as_str()][..],
        &["hover", &format!("{source}::A")],
        &["type-at", &format!("{source}:1:9")],
        &[
            "symbols",
            "A",
            "--scope",
            "source-root",
            "--source-root",
            ".",
        ],
    ] {
        let output = inspect(args);
        assert!(output.status.success(), "{args:?}: {output:?}");
        assert!(!output.stdout.is_empty(), "{args:?}: {output:?}");
    }
    let outside = root_b.join("A.java").display().to_string();
    let directory = root_b.display().to_string();
    for args in [
        &["outline", outside.as_str()][..],
        &[
            "symbols",
            "A",
            "--scope",
            "source-root",
            "--source-root",
            &directory,
        ],
    ] {
        let output = inspect(args);
        assert_eq!(output.status.code(), Some(2), "{args:?}: {output:?}");
        assert!(output.stdout.is_empty(), "{args:?}: {output:?}");
    }
}

/// The mapped transform can preview and apply within its scope; an outside
/// report destination or workspace is refused before any source changes.
#[cfg(unix)]
#[test]
fn mapped_transform_confines_diff_and_apply() {
    let host = Home::new();
    let project = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let container = tempfile::tempdir().unwrap();
    let root = resolved(project.path());
    let outside = resolved(other.path());
    let client_root = resolved(container.path());
    let original = "class A { @Deprecated static int old() { return 1; } static int replacement() { return 2; } int use() { return old(); } }\n";
    std::fs::create_dir(root.join(".vlie")).unwrap();
    std::fs::create_dir(root.join("src")).unwrap();
    std::fs::write(root.join("src/A.java"), original).unwrap();
    std::fs::write(outside.join("A.java"), original).unwrap();
    crate::script_cli::write_jar(
        &root.join("annotations.jar"),
        &[
            ("java/lang/Object", None),
            ("java/lang/annotation/Annotation", None),
            (
                "java/lang/Deprecated",
                Some("java/lang/annotation/Annotation"),
            ),
        ],
    );
    let model = serde_json::json!({"version":3,
        "model_features": vlie_sync_dispatch::MODEL_FEATURES,
        "build_files": {},
        "modules":[{"id":"main","source_roots":[{"path":"src","kind":"source","language":"java"}],"dependencies":[{"id":"test:annotations:1","group":"test","artifact":"annotations","version":"1","path":"annotations.jar","scope":"compile"}]}]});
    std::fs::write(root.join(".vlie/project.json"), model.to_string()).unwrap();
    std::os::unix::fs::symlink(&outside, root.join("outside")).unwrap();
    let address = scoped_listener(&host, &root, &outside, None);
    let mapping = format!("{}:{}", client_root.display(), root.display());
    let run = |extra: &[&str]| {
        let (_client, mut command) = client(&address, TOKEN);
        command
            .current_dir(&client_root)
            .env("VLIE_PATH_MAP", &mapping)
            .args([
                "run",
                "replace-deprecated-call",
                "--arg",
                "target=A#old",
                "--arg",
                "replacement=replacement",
            ])
            .args(extra)
            .output()
            .unwrap()
    };
    for destination in [
        outside.join("preview.patch"),
        client_root.join("outside/preview.patch"),
    ] {
        let refused = run(&["--diff", destination.to_str().unwrap()]);
        assert_eq!(refused.status.code(), Some(2), "{refused:?}");
        assert!(stderr(&refused).contains("refused"), "{refused:?}");
        assert!(!outside.join("preview.patch").exists());
    }
    for destination in [&outside, &client_root.join("outside")] {
        let refused = run(&[
            "--apply",
            "--allow-dirty",
            "--root",
            destination.to_str().unwrap(),
        ]);
        assert_eq!(refused.status.code(), Some(2), "{refused:?}");
        assert!(stderr(&refused).contains("refused"), "{refused:?}");
        assert_eq!(
            std::fs::read_to_string(outside.join("A.java")).unwrap(),
            original
        );
    }
    let preview = run(&["--diff", "preview.patch"]);
    assert!(preview.status.success(), "{preview:?}\n{}", host.log());
    assert!(
        std::fs::read_to_string(root.join("preview.patch"))
            .unwrap()
            .contains("return replacement();")
    );
    assert_eq!(
        std::fs::read_to_string(root.join("src/A.java")).unwrap(),
        original
    );
    let applied = run(&["--apply", "--allow-dirty"]);
    assert!(applied.status.success(), "{applied:?}\n{}", host.log());
    assert_eq!(
        std::fs::read_to_string(root.join("src/A.java")).unwrap(),
        original.replace("return old();", "return replacement();")
    );
    assert_eq!(
        std::fs::read_to_string(outside.join("A.java")).unwrap(),
        original
    );
}
