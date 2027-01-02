// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public-API contract tests for `vlied_output::list_groups`.

use std::io::{self, Read as _};

use serde_json::Value;
use vlie::cli::OutputFormat;
use vlied_output::list_groups;
use vlied_output::streams::set_stdout;

fn run_capturing_stdout(
    project_dir: &std::path::Path,
    config: Option<&std::path::Path>,
    format: OutputFormat,
) -> (i32, String) {
    let (mut reader, writer) = io::pipe().expect("create pipe");
    std::thread::scope(|scope| {
        let reader_handle = scope.spawn(move || {
            let mut output = String::new();
            reader.read_to_string(&mut output).expect("read stdout");
            output
        });
        let code = {
            let _scope = set_stdout(writer);
            list_groups::run(project_dir, config, format)
        };
        let output = reader_handle.join().expect("reader thread");
        (code, output)
    })
}

#[test]
fn list_groups_supports_text_compact_and_json_via_redirected_stdout() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(
        dir.path().join(".vlie.toml"),
        "[lint.groups]\nsecurity = \"error\"\n[lint.categories]\nperformance = \"warning\"\n",
    )
    .expect("write config");

    let (text_code, text_out) = run_capturing_stdout(dir.path(), None, OutputFormat::Text);
    assert_eq!(text_code, 0);
    assert!(text_out.contains("[lint.groups]\n"), "{text_out}");
    assert!(text_out.contains("[lint.categories]\n"), "{text_out}");
    assert!(
        text_out.contains("security = \"error\"\n"),
        "configured group setting should be quoted: {text_out}"
    );
    assert!(
        text_out.contains("performance = \"warning\"\n"),
        "configured category setting should be quoted: {text_out}"
    );

    // Compact output matches Text verbatim.
    let (compact_code, compact_out) = run_capturing_stdout(dir.path(), None, OutputFormat::Compact);
    assert_eq!(compact_code, 0);
    assert_eq!(compact_out, text_out);

    // JSON output parses as a single object with `groups` and `categories` arrays.
    let (json_code, json_out) = run_capturing_stdout(dir.path(), None, OutputFormat::Json);
    assert_eq!(json_code, 0);
    let parsed: Value = serde_json::from_str(json_out.trim()).expect("valid JSON listing");
    let groups = parsed["groups"].as_array().expect("groups array");
    let categories = parsed["categories"].as_array().expect("categories array");
    assert!(!groups.is_empty());
    assert!(!categories.is_empty());
    let security = groups
        .iter()
        .find(|g| g["name"] == "security")
        .expect("security group");
    assert_eq!(security["configured"], "error");
    assert!(security["members"].is_array());
    assert!(
        groups
            .iter()
            .any(|g| g["members"].as_array().is_some_and(|m| !m.is_empty())),
        "at least one group should contain members"
    );
}

#[test]
fn list_groups_renders_unconfigured_sets_without_assignment() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (code, out) = run_capturing_stdout(dir.path(), None, OutputFormat::Text);
    assert_eq!(code, 0);
    assert!(out.contains("[lint.groups]\n"), "{out}");
    assert!(out.contains("[lint.categories]\n"), "{out}");
    // With default config, groups have no `= "..."` suffix.
    assert!(
        out.lines().any(|line| line == "security"),
        "unconfigured group should appear bare: {out}"
    );
    assert!(!out.contains(" = \""));
}

#[test]
fn list_groups_rejects_unsupported_formats_with_exit_code_two() {
    let dir = tempfile::tempdir().expect("tempdir");
    for format in [
        OutputFormat::Sarif,
        OutputFormat::Agent,
        OutputFormat::Github,
        OutputFormat::Gitlab,
    ] {
        let (code, out) = run_capturing_stdout(dir.path(), None, format);
        assert_eq!(code, 2, "format={format:?}");
        assert!(out.is_empty(), "format={format:?}, out={out}");
    }
}

#[test]
fn list_groups_rejects_missing_or_non_directory_project_and_bad_config() {
    let dir = tempfile::tempdir().expect("tempdir");

    // Non-existent project directory.
    let missing = dir.path().join("absent");
    let (code, out) = run_capturing_stdout(&missing, None, OutputFormat::Text);
    assert_eq!(code, 2);
    assert!(out.is_empty());

    // Regular file as project directory.
    let file = dir.path().join("not_a_dir");
    std::fs::write(&file, "hi").expect("write file");
    let (code, out) = run_capturing_stdout(&file, None, OutputFormat::Text);
    assert_eq!(code, 2);
    assert!(out.is_empty());

    // Explicit malformed config file.
    let bad_cfg = dir.path().join("broken.toml");
    std::fs::write(&bad_cfg, "[lint\nnot valid toml").expect("write broken config");
    let (code, out) = run_capturing_stdout(dir.path(), Some(&bad_cfg), OutputFormat::Json);
    assert_eq!(code, 2);
    assert!(out.is_empty());

    // Explicit valid config with unknown lint group still succeeds (warns on stderr).
    let warn_cfg = dir.path().join("warn.toml");
    std::fs::write(
        &warn_cfg,
        "[lint.groups]\nnonexistent_group = \"warning\"\n",
    )
    .expect("write warn config");
    let (code, out) = run_capturing_stdout(dir.path(), Some(&warn_cfg), OutputFormat::Text);
    assert_eq!(code, 0);
    assert!(out.contains("[lint.groups]\n"));
}

#[test]
fn list_groups_returns_exit_code_two_when_stdout_pipe_is_closed() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (reader, writer) = io::pipe().expect("create pipe");
    drop(reader);
    let _scope = set_stdout(writer);
    let code = list_groups::run(dir.path(), None, OutputFormat::Json);
    assert_eq!(code, 2);
}
