// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! End-to-end tests for `vlie check --base <ref>` read-only Git ref overlays.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

fn run_git(dir: &Path, args: &[&str]) {
    let output = Command::new("git")
        .current_dir(dir)
        .args(args)
        .env("GIT_AUTHOR_NAME", "Test")
        .env("GIT_AUTHOR_EMAIL", "test@example.com")
        .env("GIT_COMMITTER_NAME", "Test")
        .env("GIT_COMMITTER_EMAIL", "test@example.com")
        .output()
        .expect("run git");
    assert!(
        output.status.success(),
        "git {args:?} failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn init_repo(dir: &Path) {
    run_git(dir, &["init", "-b", "main"]);
    run_git(dir, &["config", "user.name", "Test"]);
    run_git(dir, &["config", "user.email", "test@example.com"]);
    run_git(dir, &["config", "commit.gpgsign", "false"]);
}

fn snapshot_tree(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut files = BTreeMap::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).expect("read dir") {
            let entry = entry.expect("dir entry");
            let path = entry.path();
            let file_type = entry.file_type().expect("file type");
            if file_type.is_dir() {
                if entry.file_name() == ".git" {
                    continue;
                }
                stack.push(path);
            } else if file_type.is_file() {
                let rel = path.strip_prefix(root).unwrap().to_path_buf();
                files.insert(rel, std::fs::read(&path).expect("read file"));
            }
        }
    }
    files
}

fn trust_in(root: &Path, config_home: &Path) {
    let out = crate::vlie_command()
        .env("XDG_CONFIG_HOME", config_home)
        .args(["trust", "--grant", root.to_str().unwrap()])
        .output()
        .expect("run vlie trust --grant");
    assert_eq!(
        out.status.code(),
        Some(0),
        "trust failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn check_base_matches_checkout_of_head_minus_one() {
    let repo_dir = tempfile::tempdir().expect("repo tempdir");
    let checkout_dir = tempfile::tempdir().expect("checkout tempdir");
    let config_home = tempfile::tempdir().expect("config tempdir");
    let root = repo_dir.path();
    init_repo(root);

    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("src/Unchanged.java"), "class Unchanged {}\n").unwrap();
    std::fs::write(
        root.join("src/Modified.java"),
        "class Modified { int x = \"wrong\"; }\n",
    )
    .unwrap();
    std::fs::write(root.join("src/Deleted.java"), "class Deleted {\n").unwrap();
    run_git(root, &["add", "."]);
    run_git(root, &["commit", "-m", "base"]);

    // Commit 2 fixes Modified.java, deletes Deleted.java, and adds broken Added.java.
    std::fs::write(
        root.join("src/Modified.java"),
        "class Modified { int x = 1; }\n",
    )
    .unwrap();
    std::fs::remove_file(root.join("src/Deleted.java")).unwrap();
    std::fs::write(root.join("src/Added.java"), "class Added {\n").unwrap();
    run_git(root, &["add", "-A"]);
    run_git(root, &["commit", "-m", "head"]);

    // Untracked broken file in the working tree must not affect HEAD~1.
    std::fs::write(root.join("src/Untracked.java"), "class Untracked {\n").unwrap();

    // Clone and check out HEAD~1 in a separate physical directory.
    run_git(checkout_dir.path(), &["clone", root.to_str().unwrap(), "."]);
    run_git(checkout_dir.path(), &["checkout", "--quiet", "HEAD~1"]);

    trust_in(root, config_home.path());

    let base_out = crate::vlie_command()
        .env("XDG_CONFIG_HOME", config_home.path())
        .args([
            "check",
            "--base",
            "HEAD~1",
            "--format",
            "json",
            "--quiet",
            "--project",
            root.to_str().unwrap(),
        ])
        .output()
        .expect("run vlie check --base HEAD~1");

    let checkout_out = crate::vlie_command()
        .env("XDG_CONFIG_HOME", config_home.path())
        .args([
            "check",
            "--all",
            "--format",
            "json",
            "--quiet",
            "--project",
            checkout_dir.path().to_str().unwrap(),
        ])
        .output()
        .expect("run vlie check on HEAD~1 checkout");

    assert_eq!(
        base_out.status.code(),
        checkout_out.status.code(),
        "exit codes differ:\nbase stderr: {}\ncheckout stderr: {}",
        String::from_utf8_lossy(&base_out.stderr),
        String::from_utf8_lossy(&checkout_out.stderr)
    );
    assert_eq!(base_out.status.code(), Some(1));
    let base_stdout = String::from_utf8_lossy(&base_out.stdout).replace(
        &root.canonicalize().unwrap().display().to_string(),
        "<ROOT>",
    );
    let checkout_stdout = String::from_utf8_lossy(&checkout_out.stdout).replace(
        &checkout_dir
            .path()
            .canonicalize()
            .unwrap()
            .display()
            .to_string(),
        "<ROOT>",
    );
    assert_eq!(
        base_stdout, checkout_stdout,
        "diagnostics for --base HEAD~1 must match a physical checkout of HEAD~1"
    );
}

#[test]
fn check_base_leaves_working_tree_and_store_unchanged() {
    let repo_dir = tempfile::tempdir().expect("repo tempdir");
    let config_home = tempfile::tempdir().expect("config tempdir");
    let cache_home = tempfile::tempdir().expect("cache tempdir");
    let root = repo_dir.path();
    init_repo(root);

    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("src/App.java"), "class App { int x = 1; }\n").unwrap();
    run_git(root, &["add", "."]);
    run_git(root, &["commit", "-m", "base"]);

    std::fs::write(root.join("src/App.java"), "class App { int x = 2; }\n").unwrap();
    std::fs::write(root.join("src/New.java"), "class New {}\n").unwrap();
    run_git(root, &["add", "."]);
    run_git(root, &["commit", "-m", "head"]);

    // Unstaged working-tree edit and untracked file.
    std::fs::write(root.join("src/App.java"), "class App { int x = 3; }\n").unwrap();
    std::fs::write(root.join("src/Scratch.java"), "class Scratch {}\n").unwrap();

    trust_in(root, config_home.path());

    // First run populates the workspace store for the working tree.
    let first = crate::without_daemon(crate::vlie_bin())
        .env("XDG_CONFIG_HOME", config_home.path())
        .env("XDG_CACHE_HOME", cache_home.path())
        .args([
            "check",
            "--all",
            "--format",
            "json",
            "--quiet",
            "--project",
            root.to_str().unwrap(),
        ])
        .output()
        .expect("run initial vlie check");
    assert_eq!(first.status.code(), Some(0));

    let repos_store = cache_home.path().join("vlie").join("repos");
    let tree_before = snapshot_tree(root);
    let store_before = snapshot_tree(&repos_store);
    assert!(
        !store_before.is_empty(),
        "initial check should populate the workspace store"
    );

    let base_out = crate::without_daemon(crate::vlie_bin())
        .env("XDG_CONFIG_HOME", config_home.path())
        .env("XDG_CACHE_HOME", cache_home.path())
        .args([
            "check",
            "--base",
            "HEAD~1",
            "--format",
            "json",
            "--quiet",
            "--project",
            root.to_str().unwrap(),
        ])
        .output()
        .expect("run vlie check --base HEAD~1");
    assert_eq!(
        base_out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&base_out.stderr)
    );

    let tree_after = snapshot_tree(root);
    let store_after = snapshot_tree(&repos_store);
    assert_eq!(
        tree_before, tree_after,
        "working tree must be unchanged after vlie check --base"
    );
    assert_eq!(
        store_before, store_after,
        "persistent store entries must be unchanged after vlie check --base"
    );
}

#[test]
fn check_base_refuses_differing_build_files_naming_them() {
    let repo_dir = tempfile::tempdir().expect("repo tempdir");
    let config_home = tempfile::tempdir().expect("config tempdir");
    let root = repo_dir.path();
    init_repo(root);

    std::fs::write(root.join("build.gradle.kts"), "plugins { java }\n").unwrap();
    std::fs::write(root.join("App.java"), "class App {}\n").unwrap();
    run_git(root, &["add", "."]);
    run_git(root, &["commit", "-m", "base"]);

    std::fs::write(
        root.join("build.gradle.kts"),
        "plugins { java }\n// modified\n",
    )
    .unwrap();
    std::fs::write(
        root.join("settings.gradle.kts"),
        "rootProject.name = \"demo\"\n",
    )
    .unwrap();
    run_git(root, &["add", "."]);
    run_git(root, &["commit", "-m", "build change"]);

    trust_in(root, config_home.path());

    let out = crate::vlie_command()
        .env("XDG_CONFIG_HOME", config_home.path())
        .args([
            "check",
            "--base",
            "HEAD~1",
            "--quiet",
            "--project",
            root.to_str().unwrap(),
        ])
        .output()
        .expect("run vlie check --base HEAD~1");
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("build.gradle.kts") && stderr.contains("settings.gradle.kts"),
        "expected differing build files in stderr, got: {stderr}"
    );
}

#[test]
fn check_base_rejects_untrusted_workspace_and_conflicting_flags() {
    let repo_dir = tempfile::tempdir().expect("repo tempdir");
    let config_home = tempfile::tempdir().expect("config tempdir");
    let root = repo_dir.path();
    init_repo(root);

    std::fs::write(root.join("App.java"), "class App {}\n").unwrap();
    run_git(root, &["add", "."]);
    run_git(root, &["commit", "-m", "base"]);

    let untrusted = crate::vlie_command()
        .env("XDG_CONFIG_HOME", config_home.path())
        .args([
            "check",
            "--base",
            "HEAD",
            "--project",
            root.to_str().unwrap(),
        ])
        .output()
        .expect("run vlie check --base on untrusted workspace");
    assert_eq!(untrusted.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&untrusted.stderr).contains("workspace is not trusted"),
        "stderr: {}",
        String::from_utf8_lossy(&untrusted.stderr)
    );

    let dir = root.to_str().unwrap();
    for args in [
        vec!["check", "--base", "HEAD", "--watch", "--project", dir],
        vec!["check", "--base", "HEAD", "--disk", "--project", dir],
        vec![
            "check",
            "--base",
            "HEAD",
            "--dump-cst",
            "--file",
            "App.java",
            "--project",
            dir,
        ],
    ] {
        let out = crate::vlie_command()
            .args(&args)
            .output()
            .expect("run conflicting flags");
        assert_eq!(
            out.status.code(),
            Some(2),
            "expected exit 2 for {args:?}, stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

#[test]
fn check_base_daemon_revalidates_stale_session_and_preserves_editor_overlays() {
    use serde_json::json;
    use vlie_testsuite::{EndToEnd, file_uri};

    let workspace = EndToEnd::new(crate::vlie_bin(), &[("src/A.java", "class A {}\n")]);
    let root = workspace.root();
    init_repo(root);
    run_git(root, &["add", "."]);
    run_git(root, &["commit", "-m", "clean"]);

    let grant = workspace.run_on_root(&["trust", "--grant"]);
    assert_eq!(grant.status.code(), Some(0));

    // Warm the daemon's retained session with clean A.java.
    let warm =
        workspace.run_on_root(&["check", "--all", "--format", "json", "--quiet", "--project"]);
    assert_eq!(warm.status.code(), Some(0));

    // Commit a syntax error on disk without touching the daemon first.
    std::fs::write(root.join("src/A.java"), "class A {\n").unwrap();
    run_git(root, &["add", "src/A.java"]);
    run_git(root, &["commit", "-m", "syntax error"]);

    // `--base HEAD` through the daemon must revalidate and report J01004, not the stale clean text.
    let head = workspace.run_on_root(&[
        "check",
        "--base",
        "HEAD",
        "--format",
        "json",
        "--quiet",
        "--project",
    ]);
    assert_eq!(
        head.status.code(),
        Some(1),
        "stale daemon session must not mask committed error; stdout={}, stderr={}",
        String::from_utf8_lossy(&head.stdout),
        String::from_utf8_lossy(&head.stderr)
    );
    assert!(
        String::from_utf8_lossy(&head.stdout).contains("J01004"),
        "expected J01004 in stdout: {}",
        String::from_utf8_lossy(&head.stdout)
    );

    // Attach an editor with an unsaved overlay on src/A.java.
    let mut editor = workspace.editor();
    let uri = file_uri(&root.join("src/A.java"));
    editor.send(&json!({
        "jsonrpc": "2.0",
        "method": "textDocument/didOpen",
        "params": {
            "textDocument": {
                "uri": uri,
                "languageId": "java",
                "version": 1,
                "text": "class A { int unsaved = 1; }\n"
            }
        }
    }));

    // `--base HEAD~1` must still see the clean HEAD~1 commit, ignoring the unsaved overlay.
    let base = workspace.run_on_root(&[
        "check",
        "--base",
        "HEAD~1",
        "--format",
        "json",
        "--quiet",
        "--project",
    ]);
    assert_eq!(
        base.status.code(),
        Some(0),
        "expected HEAD~1 to be clean; stdout={}, stderr={}",
        String::from_utf8_lossy(&base.stdout),
        String::from_utf8_lossy(&base.stderr)
    );
    editor.send(&json!({"jsonrpc": "2.0", "id": 99, "method": "shutdown"}));
    editor.receive_until(|message| message["id"] == 99);
    editor.send(&json!({"jsonrpc": "2.0", "method": "exit"}));
    assert_eq!(editor.exit_code(), 0);
}

#[test]
fn check_base_matches_checkout_for_maven_ref_only_root_kotlin_and_ignored_files() {
    let repo_dir = tempfile::tempdir().expect("repo tempdir");
    let checkout_dir = tempfile::tempdir().expect("checkout tempdir");
    let config_home = tempfile::tempdir().expect("config tempdir");
    let root = repo_dir.path();
    init_repo(root);

    std::fs::write(root.join(".gitignore"), "Local.java\n").unwrap();
    std::fs::write(
        root.join("pom.xml"),
        "<project><properties><maven.compiler.source>8</maven.compiler.source></properties></project>\n",
    )
    .unwrap();
    std::fs::create_dir_all(root.join("src/main/java/p")).unwrap();
    std::fs::create_dir_all(root.join("src/main/kotlin/p")).unwrap();
    std::fs::create_dir_all(root.join("src/test/java/p")).unwrap();
    std::fs::write(
        root.join("src/main/java/p/M.java"),
        "package p; class M {}\n",
    )
    .unwrap();
    std::fs::write(
        root.join("src/main/kotlin/p/K.kt"),
        "package p\nfun k() { val a = 1; a = 2 }\n",
    )
    .unwrap();
    std::fs::write(
        root.join("src/test/java/p/T.java"),
        "package p; class T { void f() { var x = 1; } }\n",
    )
    .unwrap();
    run_git(root, &["add", "."]);
    run_git(root, &["commit", "-m", "base"]);

    // Commit 2 deletes src/test completely and fixes K.kt.
    std::fs::remove_dir_all(root.join("src/test")).unwrap();
    std::fs::write(
        root.join("src/main/kotlin/p/K.kt"),
        "package p\nfun k() {}\n",
    )
    .unwrap();
    run_git(root, &["add", "-A"]);
    run_git(root, &["commit", "-m", "head"]);

    // Git-ignored broken source in the working tree must not appear at HEAD~1.
    std::fs::write(root.join("src/main/java/p/Local.java"), "class Local {\n").unwrap();

    run_git(checkout_dir.path(), &["clone", root.to_str().unwrap(), "."]);
    run_git(checkout_dir.path(), &["checkout", "--quiet", "HEAD~1"]);

    trust_in(root, config_home.path());

    let base_out = crate::vlie_command()
        .env("XDG_CONFIG_HOME", config_home.path())
        .args([
            "check",
            "--base",
            "HEAD~1",
            "--format",
            "json",
            "--quiet",
            "--project",
            root.to_str().unwrap(),
        ])
        .output()
        .expect("run vlie check --base HEAD~1");

    let checkout_out = crate::vlie_command()
        .env("XDG_CONFIG_HOME", config_home.path())
        .args([
            "check",
            "--all",
            "--format",
            "json",
            "--quiet",
            "--project",
            checkout_dir.path().to_str().unwrap(),
        ])
        .output()
        .expect("run vlie check on HEAD~1 checkout");

    assert_eq!(base_out.status.code(), checkout_out.status.code());
    assert_eq!(base_out.status.code(), Some(1));
    let base_stdout = String::from_utf8_lossy(&base_out.stdout).replace(
        &root.canonicalize().unwrap().display().to_string(),
        "<ROOT>",
    );
    let checkout_stdout = String::from_utf8_lossy(&checkout_out.stdout).replace(
        &checkout_dir
            .path()
            .canonicalize()
            .unwrap()
            .display()
            .to_string(),
        "<ROOT>",
    );
    assert_eq!(base_stdout, checkout_stdout);
}

#[test]
fn check_base_refuses_referenced_build_inputs_and_lombok_config() {
    let repo_dir = tempfile::tempdir().expect("repo tempdir");
    let config_home = tempfile::tempdir().expect("config tempdir");
    let root = repo_dir.path();
    init_repo(root);

    std::fs::write(
        root.join("settings.gradle.kts"),
        "dependencyResolutionManagement { versionCatalogs { create(\"libs\") { from(files(\"deps.toml\")) } } }\n",
    )
    .unwrap();
    std::fs::write(root.join("deps.toml"), "[versions]\nfoo = \"1.0\"\n").unwrap();
    std::fs::write(
        root.join("lombok.config"),
        "lombok.accessors.fluent = false\n",
    )
    .unwrap();
    std::fs::write(root.join("App.java"), "class App {}\n").unwrap();
    run_git(root, &["add", "."]);
    run_git(root, &["commit", "-m", "base"]);

    std::fs::write(root.join("deps.toml"), "[versions]\nfoo = \"2.0\"\n").unwrap();
    std::fs::write(
        root.join("lombok.config"),
        "lombok.accessors.fluent = true\n",
    )
    .unwrap();
    run_git(root, &["add", "."]);
    run_git(root, &["commit", "-m", "config change"]);

    trust_in(root, config_home.path());

    let out = crate::vlie_command()
        .env("XDG_CONFIG_HOME", config_home.path())
        .args([
            "check",
            "--base",
            "HEAD~1",
            "--quiet",
            "--project",
            root.to_str().unwrap(),
        ])
        .output()
        .expect("run vlie check --base HEAD~1");
    assert_eq!(out.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("deps.toml") && stderr.contains("lombok.config"),
        "expected deps.toml and lombok.config in stderr, got: {stderr}"
    );
}

#[test]
fn eval_and_mcp_vlie_eval_query_base_ref_overlay() {
    use serde_json::json;
    use vlie_testsuite::EndToEnd;

    let workspace = EndToEnd::new(
        crate::vlie_bin(),
        &[("src/OldName.java", "class OldName {}\n")],
    );
    let root = workspace.root();
    init_repo(root);
    run_git(root, &["add", "."]);
    run_git(root, &["commit", "-m", "base"]);

    std::fs::remove_file(root.join("src/OldName.java")).unwrap();
    std::fs::write(root.join("src/NewName.java"), "class NewName {}\n").unwrap();
    run_git(root, &["add", "-A"]);
    run_git(root, &["commit", "-m", "rename"]);

    let grant = workspace.run_on_root(&["trust", "--grant"]);
    assert_eq!(grant.status.code(), Some(0));

    // `vlie eval --base HEAD~1` sees OldName and not NewName.
    let eval_out = workspace
        .vlie()
        .args([
            "eval",
            "--root",
            root.to_str().unwrap(),
            "--base",
            "HEAD~1",
            "workspace.files(\"**/OldName.java\").total * 10 + workspace.files(\"**/NewName.java\").total",
        ])
        .output()
        .expect("run vlie eval --base HEAD~1");
    assert_eq!(
        eval_out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&eval_out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&eval_out.stdout).trim(), "10");

    // MCP `vlie_eval` with `"base": "HEAD~1"` queries the ref overlay too.
    let mut mcp = workspace.agent();
    let result = mcp.eval(&json!({
        "script": "workspace.files(\"**/OldName.java\").total * 10 + workspace.files(\"**/NewName.java\").total",
        "base": "HEAD~1"
    }));
    assert_eq!(result["isError"], json!(false), "mcp result: {result}");
    let text = result["content"][0]["text"].as_str().unwrap_or_default();
    assert_eq!(text.trim(), "10", "mcp result: {result}");

    // `base` + `disk: true` is rejected as an invalid argument.
    let conflict = mcp.eval(&json!({
        "script": "1",
        "base": "HEAD~1",
        "disk": true
    }));
    assert_eq!(
        conflict["isError"],
        json!(true),
        "conflict result: {conflict}"
    );
}
