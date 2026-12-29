// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Sibling Git worktree attachment, isolation, template reuse vs build-file
//! resync, root-removal teardown, and `vlie daemon list` reporting (`REQ-6223`).

use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};

use serde_json::{Value, json};
use vlie_testsuite::file_uri;

use super::{Home, eventually};

fn git(dir: &Path, args: &[&str]) {
    let status = Command::new("git")
        .current_dir(dir)
        .args([
            "-c",
            "user.name=test",
            "-c",
            "user.email=test@example.com",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=/dev/null",
            // A checkout must hold the bytes the test wrote, as Git for
            // Windows turns line ends into CRLF by default.
            "-c",
            "core.autocrlf=false",
        ])
        .args(args)
        .status()
        .expect("git runs");
    assert!(status.success(), "git {args:?} failed: {status}");
}

fn check_json(home: &Home, root: &Path, extra: &[&str]) -> (i32, Vec<Value>) {
    let output = home
        .vlie()
        .args(["check", "--all", "--quiet", "--format", "json"])
        .args(extra)
        .arg("--project")
        .arg(root)
        .output()
        .expect("vlie check runs");
    let code = output.status.code().expect("exit code");
    let stdout = String::from_utf8(output.stdout).expect("utf-8 stdout");
    let mut diagnostics = Vec::new();
    for line in stdout.lines().filter(|line| !line.trim().is_empty()) {
        let parsed: Value = serde_json::from_str(line).unwrap_or_else(|e| {
            panic!(
                "invalid ndjson ({e}): line={line} stderr={}",
                String::from_utf8_lossy(&output.stderr)
            )
        });
        diagnostics.push(parsed);
    }
    (code, diagnostics)
}

fn source_errors(diagnostics: &[Value]) -> Vec<&Value> {
    diagnostics
        .iter()
        .filter(|d| d["severity"] == "error")
        .collect()
}

fn daemon_list_json(home: &Home) -> Value {
    let output = home
        .vlie()
        .args(["daemon", "list", "--format", "json"])
        .output()
        .expect("vlie daemon list runs");
    assert!(output.status.success(), "{output:?}");
    serde_json::from_slice(&output.stdout).expect("valid json")
}

fn send_lsp(stdin: &mut impl Write, message: &Value) {
    let body = serde_json::to_string(message).unwrap();
    write!(stdin, "Content-Length: {}\r\n\r\n{}", body.len(), body).unwrap();
    stdin.flush().unwrap();
}

fn read_lsp(reader: &mut BufReader<impl Read>) -> Value {
    let mut content_length = 0usize;
    loop {
        let mut line = String::new();
        let n = reader.read_line(&mut line).unwrap();
        assert!(n > 0, "unexpected EOF reading LSP header");
        let trimmed = line.trim();
        if trimmed.is_empty() {
            break;
        }
        if let Some(len) = trimmed.strip_prefix("Content-Length:") {
            content_length = len.trim().parse().unwrap();
        }
    }
    let mut buf = vec![0u8; content_length];
    reader.read_exact(&mut buf).unwrap();
    serde_json::from_slice(&buf).unwrap()
}

fn spawn_lsp_on_root(home: &Home, root: &Path) -> (Child, BufReader<std::process::ChildStdout>) {
    let mut child = home
        .vlie()
        .arg("lsp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("vlie lsp spawns");
    let mut reader = BufReader::new(child.stdout.take().unwrap());
    let stdin = child.stdin.as_mut().unwrap();
    let uri = file_uri(&root.canonicalize().unwrap());
    send_lsp(
        stdin,
        &json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "processId": null,
                "rootUri": uri,
                "workspaceFolders": [{ "uri": uri, "name": "ws" }],
                "capabilities": {}
            }
        }),
    );
    loop {
        let msg = read_lsp(&mut reader);
        if msg.get("id") == Some(&json!(1)) {
            break;
        }
    }
    send_lsp(
        stdin,
        &json!({ "jsonrpc": "2.0", "method": "initialized", "params": {} }),
    );
    // Wait until the LSP has finished indexing and responds to a simple request.
    send_lsp(
        stdin,
        &json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "workspace/symbol",
            "params": { "query": "C0" }
        }),
    );
    loop {
        let msg = read_lsp(&mut reader);
        if msg.get("id") == Some(&json!(2)) {
            break;
        }
    }
    (child, reader)
}

fn spawn_lsp_with_progress(
    home: &Home,
    root: &Path,
) -> (Child, BufReader<std::process::ChildStdout>, Vec<String>) {
    let mut child = home
        .vlie()
        .arg("lsp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("vlie lsp spawns");
    let mut reader = BufReader::new(child.stdout.take().unwrap());
    let stdin = child.stdin.as_mut().unwrap();
    let uri = file_uri(&root.canonicalize().unwrap());
    send_lsp(
        stdin,
        &json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "processId": null,
                "rootUri": uri,
                "workspaceFolders": [{ "uri": uri, "name": "ws" }],
                "capabilities": {
                    "window": { "workDoneProgress": true }
                }
            }
        }),
    );
    loop {
        let msg = read_lsp(&mut reader);
        if msg.get("id") == Some(&json!(1)) {
            break;
        }
    }
    send_lsp(
        stdin,
        &json!({ "jsonrpc": "2.0", "method": "initialized", "params": {} }),
    );
    // Answer `window/workDoneProgress/create` and collect `$/progress` reports
    // until indexing finishes (`kind == "end"`).
    let mut progress_messages = Vec::new();
    loop {
        let msg = read_lsp(&mut reader);
        if msg.get("method") == Some(&json!("window/workDoneProgress/create"))
            && let Some(req_id) = msg.get("id").cloned()
        {
            send_lsp(
                stdin,
                &json!({ "jsonrpc": "2.0", "id": req_id, "result": null }),
            );
            continue;
        }
        if msg.get("method") == Some(&json!("$/progress")) {
            let value = &msg["params"]["value"];
            if let Some(message) = value["message"].as_str() {
                progress_messages.push(message.to_owned());
            }
            if value["kind"] == "end" {
                break;
            }
        }
    }
    (child, reader, progress_messages)
}

/// REQ-6223: diagnostics, disk edits, and LSP open-buffer overlays in one
/// worktree never leak into a sibling worktree hosted in the same daemon, and
/// `vlie daemon list` reports repo groups, shared entries, and delta sizes.
#[test]
fn sibling_worktrees_isolate_diagnostics_edits_and_lsp_overlays() {
    let home = Home::new();
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().join("base space");
    let sibling = tmp.path().join("sibling");
    std::fs::create_dir_all(base.join("src")).unwrap();
    assert!(file_uri(&base.canonicalize().unwrap()).contains("base%20space"));
    for i in 0..8 {
        std::fs::write(
            base.join(format!("src/C{i}.java")),
            format!("class C{i} {{ int f() {{ return {i}; }} }}\n"),
        )
        .unwrap();
    }
    git(&base, &["init", "-q"]);
    git(&base, &["add", "-A"]);
    git(&base, &["commit", "-qm", "init"]);
    git(
        &base,
        &[
            "worktree",
            "add",
            "-q",
            "--detach",
            sibling.to_str().unwrap(),
        ],
    );

    // Modify one file in sibling with a deterministic error.
    std::fs::write(
        sibling.join("src/C1.java"),
        "class C1 { int f() { return \"wrong\"; } }\n",
    )
    .unwrap();

    let (code_a, json_a) = check_json(&home, &base, &["--no-sync"]);
    assert_eq!(code_a, 0, "base should be clean: {json_a:?}");
    assert!(source_errors(&json_a).is_empty(), "{json_a:?}");

    let (code_b, json_b) = check_json(&home, &sibling, &["--no-sync"]);
    assert_eq!(code_b, 1, "sibling should report its modified file's error");
    let diags_b = source_errors(&json_b);
    assert!(!diags_b.is_empty(), "{json_b:?}");
    assert!(
        diags_b
            .iter()
            .all(|d| d["file"].as_str().unwrap().ends_with("C1.java")),
        "only C1.java should fail in sibling: {diags_b:?}"
    );
    home.only_daemon();

    // Verify `vlie daemon list` reports repo groups, shared entries, and delta sizes.
    let list = daemon_list_json(&home);
    let sessions = list.as_array().expect("list array");
    assert_eq!(sessions.len(), 2, "{sessions:?}");
    let base_canon = base.canonicalize().unwrap().to_string_lossy().into_owned();
    let sibling_canon = sibling
        .canonicalize()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let info_a = sessions.iter().find(|s| s["root"] == base_canon).unwrap();
    let info_b = sessions
        .iter()
        .find(|s| s["root"] == sibling_canon)
        .unwrap();
    assert!(info_a["repo_group"].as_str().is_some_and(|g| !g.is_empty()));
    assert_eq!(info_a["repo_group"], info_b["repo_group"]);
    assert_eq!(info_a["shared_entries"], 7);
    assert_eq!(info_b["shared_entries"], 7);
    assert!(info_a["delta_files"].is_null());
    assert_eq!(info_b["delta_files"], 1);

    let list_text = String::from_utf8(
        home.vlie()
            .args(["daemon", "list"])
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap();
    assert!(list_text.contains("group "), "{list_text}");
    assert!(list_text.contains("7 shared"), "{list_text}");
    assert!(list_text.contains("delta 1"), "{list_text}");

    // Disk edit in base must never appear in sibling.
    std::fs::write(
        base.join("src/C2.java"),
        "class C2 { int f() { return \"base_error\"; } }\n",
    )
    .unwrap();
    let (code_a2, json_a2) = check_json(&home, &base, &["--no-sync"]);
    assert_eq!(code_a2, 1);
    let errors_a2 = source_errors(&json_a2);
    assert!(!errors_a2.is_empty());
    assert!(
        errors_a2
            .iter()
            .all(|d| d["file"].as_str().unwrap().ends_with("C2.java"))
    );
    let (code_b2, json_b2) = check_json(&home, &sibling, &["--no-sync"]);
    assert_eq!(code_b2, 1);
    let errors_b2 = source_errors(&json_b2);
    assert!(!errors_b2.is_empty());
    assert!(
        errors_b2
            .iter()
            .all(|d| d["file"].as_str().unwrap().ends_with("C1.java")),
        "base's disk edit leaked into sibling: {json_b2:?}"
    );

    // Open an LSP session on base with an unsaved broken overlay on shared file C0.java.
    let (mut lsp, mut lsp_reader) = spawn_lsp_on_root(&home, &base);
    let c0_uri = file_uri(&base.join("src/C0.java").canonicalize().unwrap());
    send_lsp(
        lsp.stdin.as_mut().unwrap(),
        &json!({
            "jsonrpc": "2.0",
            "method": "textDocument/didOpen",
            "params": {
                "textDocument": {
                    "uri": c0_uri,
                    "languageId": "java",
                    "version": 1,
                    "text": "class C0 { int brokenOverlay() { return \"bad\"; } }\n"
                }
            }
        }),
    );
    // Wait until the LSP publishes diagnostics for the overlay in base.
    loop {
        let msg = read_lsp(&mut lsp_reader);
        if msg.get("method") == Some(&json!("textDocument/publishDiagnostics"))
            && msg["params"]["uri"] == json!(c0_uri)
            && !msg["params"]["diagnostics"].as_array().unwrap().is_empty()
        {
            break;
        }
    }

    // Sibling check must NEVER see base's unsaved LSP overlay on C0.java.
    let (code_b3, json_b3) = check_json(&home, &sibling, &["--no-sync"]);
    assert_eq!(code_b3, 1);
    let errors_b3 = source_errors(&json_b3);
    assert!(!errors_b3.is_empty());
    assert!(
        errors_b3
            .iter()
            .all(|d| d["file"].as_str().unwrap().ends_with("C1.java")),
        "base's LSP overlay leaked into sibling: {json_b3:?}"
    );

    send_lsp(
        lsp.stdin.as_mut().unwrap(),
        &json!({ "jsonrpc": "2.0", "id": 99, "method": "shutdown", "params": null }),
    );
    send_lsp(
        lsp.stdin.as_mut().unwrap(),
        &json!({ "jsonrpc": "2.0", "method": "exit", "params": null }),
    );
    let _ = lsp.wait();
    home.only_daemon();
}

/// REQ-6223: a sibling with identical build files reuses the build-fingerprint
/// template without running the build tool, while modifying `build.gradle.kts`
/// triggers a real sync for that worktree only.
#[test]
fn modifying_build_file_triggers_real_sync_only_for_that_worktree() {
    let home = Home::new();
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().join("base");
    let sibling = tmp.path().join("sibling");
    let sync_log = tmp.path().join("sync-runs.log");
    std::fs::create_dir_all(base.join("src")).unwrap();
    std::fs::write(base.join("src/A.java"), "class A {}\n").unwrap();
    std::fs::write(base.join("build.gradle.kts"), "// initial build\n").unwrap();

    let log_str = sync_log.to_str().unwrap();
    super::parity::write_build(
        &base,
        &format!("pwd >> \"{log_str}\"\nmkdir -p .vlie && cp model.json .vlie/sync-output.json"),
        &format!(
            "cd >> \"{log_str}\"\nif not exist .vlie mkdir .vlie\ncopy model.json .vlie\\sync-output.json >nul"
        ),
    );
    git(&base, &["init", "-q"]);
    git(&base, &["add", "-A"]);
    git(&base, &["commit", "-qm", "init"]);
    git(
        &base,
        &[
            "worktree",
            "add",
            "-q",
            "--detach",
            sibling.to_str().unwrap(),
        ],
    );

    // Sync base once with --trust to trust base and publish the build-fingerprint template.
    let sync = home
        .vlie()
        .args(["sync", "--trust", "--capture", "off"])
        .current_dir(&base)
        .output()
        .unwrap();
    assert!(sync.status.success(), "{sync:?}");
    // Also mark sibling trusted in the test's isolated trust list without running its build tool.
    let trust_file = home.dir.path().join("config/vlie/trust.toml");
    let mut trust_text = std::fs::read_to_string(&trust_file).unwrap();
    let sibling_canon = sibling.canonicalize().unwrap();
    trust_text.push_str(&format!(
        "\n[[workspaces]]\nroot = {:?}\ntrusted_at = \"2026-12-25T00:00:00Z\"\n",
        sibling_canon.to_string_lossy()
    ));
    std::fs::write(&trust_file, trust_text).unwrap();
    let runs_after_base = std::fs::read_to_string(&sync_log).unwrap();
    assert_eq!(runs_after_base.lines().count(), 1, "{runs_after_base}");

    // Warm base in the daemon.
    let (code_a, _) = check_json(&home, &base, &[]);
    assert_eq!(code_a, 0);

    // Sibling has identical build files -> materializes template in-process
    // without running gradlew!
    assert!(!sibling.join(".vlie/project.json").exists());
    let (code_b, _) = check_json(&home, &sibling, &[]);
    assert_eq!(code_b, 0);
    assert!(
        sibling.join(".vlie/project.json").is_file(),
        "sibling should materialize .vlie/project.json from template"
    );
    let runs_after_sibling_template = std::fs::read_to_string(&sync_log).unwrap();
    assert_eq!(
        runs_after_sibling_template.lines().count(),
        1,
        "template reuse must not run gradlew: {runs_after_sibling_template}"
    );

    // Modify build.gradle.kts in sibling -> must trigger a real sync for sibling ONLY.
    std::fs::write(sibling.join("build.gradle.kts"), "// modified in sibling\n").unwrap();
    let (code_b2, _) = check_json(&home, &sibling, &[]);
    assert_eq!(code_b2, 0);
    let runs_after_sibling_edit = std::fs::read_to_string(&sync_log).unwrap();
    let lines: Vec<_> = runs_after_sibling_edit.lines().collect();
    assert_eq!(
        lines.len(),
        2,
        "modifying build.gradle.kts must trigger one real sync: {runs_after_sibling_edit}"
    );
    assert_eq!(
        Path::new(lines[1]).canonicalize().unwrap(),
        sibling.canonicalize().unwrap(),
        "sync must run for the sibling worktree"
    );

    // Re-checking base must NOT trigger a sync for base.
    let (code_a2, _) = check_json(&home, &base, &[]);
    assert_eq!(code_a2, 0);
    let runs_after_base_recheck = std::fs::read_to_string(&sync_log).unwrap();
    assert_eq!(
        runs_after_base_recheck.lines().count(),
        2,
        "base must not re-sync when only sibling modified its build file"
    );
    home.only_daemon();
}

/// REQ-6223: after `git worktree remove`, the removed worktree's session is
/// torn down and its interner references are released.
#[test]
fn git_worktree_remove_tears_down_session_and_reclaims_shared_entries() {
    let home = Home::new();
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().join("base");
    let sibling = tmp.path().join("sibling");
    std::fs::create_dir_all(base.join("src")).unwrap();
    for i in 0..6 {
        std::fs::write(
            base.join(format!("src/C{i}.java")),
            format!("class C{i} {{}}\n"),
        )
        .unwrap();
    }
    git(&base, &["init", "-q"]);
    git(&base, &["add", "-A"]);
    git(&base, &["commit", "-qm", "init"]);
    git(
        &base,
        &[
            "worktree",
            "add",
            "-q",
            "--detach",
            sibling.to_str().unwrap(),
        ],
    );
    std::fs::write(sibling.join("src/C0.java"), "class C0 { int onlyB = 1; }\n").unwrap();

    assert_eq!(check_json(&home, &base, &["--no-sync"]).0, 0);
    assert_eq!(check_json(&home, &sibling, &["--no-sync"]).0, 0);

    let before = daemon_list_json(&home);
    assert_eq!(before.as_array().unwrap().len(), 2, "{before}");

    git(
        &base,
        &["worktree", "remove", "--force", sibling.to_str().unwrap()],
    );

    let base_canon = base.canonicalize().unwrap().to_string_lossy().into_owned();
    eventually(
        "removed worktree session is gone and shared count drops to 0",
        || {
            let list = daemon_list_json(&home);
            let sessions = list.as_array().unwrap();
            sessions.len() == 1
                && sessions[0]["root"] == base_canon
                && sessions[0]["shared_entries"] == 0
        },
    );
    home.only_daemon();
}

/// REQ-6223: fast sibling attach falls back to seeded discovery whenever a
/// source file exists in the target that is missing from the base snapshot:
/// (a) a file committed in the base after its session loaded; (b) a Git-ignored
/// source file present only in the sibling worktree.
#[test]
fn fast_attach_indexes_base_post_load_commits_and_target_gitignored_sources() {
    let home = Home::new();
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().join("base");
    let sibling_post_commit = tmp.path().join("sibling-post-commit");
    let sibling_ignored = tmp.path().join("sibling-ignored");
    std::fs::create_dir_all(base.join("src")).unwrap();
    std::fs::write(base.join(".gitignore"), "src/Local.java\n").unwrap();
    for i in 0..6 {
        std::fs::write(
            base.join(format!("src/C{i}.java")),
            format!("class C{i} {{ int v = {i}; }}\n"),
        )
        .unwrap();
    }
    git(&base, &["init", "-q"]);
    git(&base, &["add", "-A"]);
    git(&base, &["commit", "-qm", "init"]);

    // Warm base with 6 files.
    assert_eq!(check_json(&home, &base, &["--no-sync"]).0, 0);

    // Case (b): Git-ignored src/Local.java with a J08001 error only in sibling.
    git(
        &base,
        &[
            "worktree",
            "add",
            "-q",
            "--detach",
            sibling_ignored.to_str().unwrap(),
        ],
    );
    std::fs::write(
        sibling_ignored.join("src/Local.java"),
        "class Local { int bad() { return \"oops\"; } }\n",
    )
    .unwrap();
    let (code_ignored, diags_ignored) = check_json(&home, &sibling_ignored, &["--no-sync"]);
    assert_eq!(
        code_ignored, 1,
        "first check must report J08001 in ignored target-only source: {diags_ignored:?}"
    );
    assert!(
        source_errors(&diags_ignored).iter().any(|d| d["file"]
            .as_str()
            .is_some_and(|f| f.ends_with("Local.java"))),
        "expected error on Local.java: {diags_ignored:?}"
    );
    let ignored_canon = sibling_ignored
        .canonicalize()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let list = daemon_list_json(&home);
    let ignored_entry = list
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["root"] == ignored_canon)
        .expect("ignored sibling listed");
    assert_eq!(ignored_entry["files"], 7, "{ignored_entry}");

    // Case (a): commit a 7th file in base AFTER base loaded, then attach sibling.
    std::fs::write(base.join("src/C6.java"), "class C6 {}\n").unwrap();
    git(&base, &["add", "-A"]);
    git(&base, &["commit", "-qm", "add C6"]);
    git(
        &base,
        &[
            "worktree",
            "add",
            "-q",
            "--detach",
            sibling_post_commit.to_str().unwrap(),
        ],
    );
    let (code_post, _) = check_json(&home, &sibling_post_commit, &["--no-sync"]);
    assert_eq!(code_post, 0);
    let post_canon = sibling_post_commit
        .canonicalize()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let list = daemon_list_json(&home);
    let post_entry = list
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["root"] == post_canon)
        .expect("post-commit sibling listed");
    assert_eq!(post_entry["files"], 7, "{post_entry}");
    home.only_daemon();
}

/// REQ-6223, REQ-8808: an editor session reports `Indexing: N/M files`, serves
/// as a warm sibling base across finite checks and a second attached editor,
/// refreshes its published base on disk updates without leaking overlays, and
/// an editor on a sibling attaches via delta.
#[test]
fn editor_base_and_sibling_survive_checks_second_editor_and_disk_updates() {
    let home = Home::new();
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().join("base");
    let sibling_check = tmp.path().join("sibling-check");
    let sibling_lsp = tmp.path().join("sibling-lsp");
    std::fs::create_dir_all(base.join("src")).unwrap();
    for i in 0..6 {
        std::fs::write(
            base.join(format!("src/C{i}.java")),
            format!("class C{i} {{ int v = {i}; }}\n"),
        )
        .unwrap();
    }
    git(&base, &["init", "-q"]);
    git(&base, &["add", "-A"]);
    git(&base, &["commit", "-qm", "init"]);
    for sib in [&sibling_check, &sibling_lsp] {
        git(
            &base,
            &["worktree", "add", "-q", "--detach", sib.to_str().unwrap()],
        );
    }

    // Start LSP editor #1 on base and verify `Indexing: N/M files` progress.
    let (mut editor_a1, _reader_a1, progress_a1) = spawn_lsp_with_progress(&home, &base);
    assert!(
        progress_a1
            .iter()
            .any(|msg| msg.starts_with("Indexing:") && msg.ends_with("/6 files")),
        "daemon-hosted LSP must emit Indexing: N/M files progress: {progress_a1:?}"
    );

    let base_canon = base.canonicalize().unwrap().to_string_lossy().into_owned();
    let assert_base_lsp_files = |expected_files: u64, context: &str| {
        let list = daemon_list_json(&home);
        let entry = list
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["root"] == base_canon)
            .unwrap_or_else(|| panic!("base missing ({context}): {list}"));
        assert_eq!(entry["kind"], "lsp", "{context}: {entry}");
        assert_eq!(entry["files"], expected_files, "{context}: {entry}");
    };
    assert_base_lsp_files(6, "after editor #1 indexed");

    // A finite check on the editor-open root must keep its file count and base.
    assert_eq!(check_json(&home, &base, &["--no-sync"]).0, 0);
    assert_base_lsp_files(6, "after finite check on editor root");

    // Attaching a second editor on the same root must also keep its file count and base.
    let (mut editor_a2, _reader_a2) = spawn_lsp_on_root(&home, &base);
    assert_base_lsp_files(6, "after second editor attached");

    // Open an unsaved overlay on C0 in editor #1, and write a new on-disk file
    // C6 in base (notifying watched files) to verify disk-only base refresh.
    send_lsp(
        editor_a1.stdin.as_mut().unwrap(),
        &json!({
            "jsonrpc": "2.0",
            "method": "textDocument/didOpen",
            "params": {
                "textDocument": {
                    "uri": file_uri(&base.join("src/C0.java").canonicalize().unwrap()),
                    "languageId": "java",
                    "version": 1,
                    "text": "class C0 { int bad() { return \"overlay\"; } }\n"
                }
            }
        }),
    );
    let new_file = base.join("src/C6.java");
    std::fs::write(&new_file, "class C6 {}\n").unwrap();
    send_lsp(
        editor_a1.stdin.as_mut().unwrap(),
        &json!({
            "jsonrpc": "2.0",
            "method": "workspace/didChangeWatchedFiles",
            "params": {
                "changes": [{ "uri": file_uri(&new_file.canonicalize().unwrap()), "type": 1 }]
            }
        }),
    );
    eventually(
        "editor base refreshes file count to 7 after disk create",
        || {
            let list = daemon_list_json(&home);
            list.as_array()
                .unwrap()
                .iter()
                .any(|s| s["root"] == base_canon && s["kind"] == "lsp" && s["files"] == 7)
        },
    );

    // A sibling check must attach via delta to the editor's warm base (not cold),
    // and must NOT see the unsaved overlay on C0.
    let (code_sib, diags_sib) = check_json(&home, &sibling_check, &["--no-sync"]);
    assert_eq!(
        code_sib, 0,
        "sibling must not see editor overlay: {diags_sib:?}"
    );
    let sib_check_canon = sibling_check
        .canonicalize()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let list = daemon_list_json(&home);
    let sib_check_entry = list
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["root"] == sib_check_canon)
        .expect("sibling check listed");
    assert!(
        sib_check_entry["delta_files"].is_u64(),
        "sibling check must attach via delta to editor base: {sib_check_entry}"
    );

    // An editor session on a sibling worktree also attaches via delta and emits progress.
    std::fs::write(
        sibling_lsp.join("src/C1.java"),
        "class C1 { int changed = 1; }\n",
    )
    .unwrap();
    let (mut editor_c, _reader_c, progress_c) = spawn_lsp_with_progress(&home, &sibling_lsp);
    assert!(
        progress_c
            .iter()
            .any(|msg| msg.starts_with("Indexing:") && msg.ends_with("/6 files")),
        "sibling LSP must also emit Indexing: N/M files progress: {progress_c:?}"
    );
    let sib_lsp_canon = sibling_lsp
        .canonicalize()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let list = daemon_list_json(&home);
    let sib_lsp_entry = list
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["root"] == sib_lsp_canon)
        .expect("sibling lsp listed");
    assert_eq!(sib_lsp_entry["kind"], "lsp");
    assert!(
        sib_lsp_entry["delta_files"].is_u64(),
        "sibling editor must attach via delta: {sib_lsp_entry}"
    );
    assert!(
        sib_lsp_entry["shared_entries"].as_u64().unwrap_or(0) >= 5,
        "sibling editor must share unchanged entries: {sib_lsp_entry}"
    );

    let _ = editor_c.kill();
    let _ = editor_c.wait();
    let _ = editor_a2.kill();
    let _ = editor_a2.wait();
    let _ = editor_a1.kill();
    let _ = editor_a1.wait();
    home.only_daemon();
}
