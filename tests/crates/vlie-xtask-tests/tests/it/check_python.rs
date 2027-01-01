// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Integration tests for `cargo xtask check-python` and the no-Python toolchain policy.

use std::fs;
use std::process::Command;

use anyhow::Result;

use crate::support::repo_root;

#[test]
fn check_python_passes_on_repository_root() -> Result<()> {
    let out = Command::new(crate::xtask())
        .arg("check-python")
        .current_dir(repo_root()?)
        .output()?;
    assert!(
        out.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("0 disallowed"), "{stdout}");
    Ok(())
}

#[test]
fn check_python_cli_fails_when_new_python_file_is_tracked() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();

    assert!(
        Command::new("git")
            .args(["init", "-q"])
            .current_dir(root)
            .status()?
            .success()
    );
    fs::create_dir_all(root.join("tools"))?;
    fs::write(root.join("tools/extra.py"), "print('nope')\n")?;
    assert!(
        Command::new("git")
            .args(["add", "tools/extra.py"])
            .current_dir(root)
            .status()?
            .success()
    );

    let out = Command::new(crate::xtask())
        .arg("check-python")
        .current_dir(root)
        .output()?;
    assert!(!out.status.success(), "expected failure for tools/extra.py");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("tools/extra.py"), "{stderr}");
    assert!(stderr.contains("editors/sublime/plugin.py"), "{stderr}");
    Ok(())
}

#[test]
fn root_mise_has_no_python_and_policies_workflow_enforces_check_python() -> Result<()> {
    let root = repo_root()?;
    let mise_toml = fs::read_to_string(root.join("mise.toml"))?;
    let parsed: toml::Value = toml::from_str(&mise_toml)?;
    let tools = parsed
        .get("tools")
        .and_then(toml::Value::as_table)
        .expect("root mise.toml has [tools]");
    assert!(
        !tools.contains_key("python"),
        "root mise.toml must not pin python"
    );

    let sublime_mise = fs::read_to_string(root.join("editors/sublime/mise.toml"))?;
    let sublime_parsed: toml::Value = toml::from_str(&sublime_mise)?;
    let sublime_tools = sublime_parsed
        .get("tools")
        .and_then(toml::Value::as_table)
        .expect("editors/sublime/mise.toml has [tools]");
    assert!(
        sublime_tools.contains_key("python"),
        "editors/sublime/mise.toml must pin python for Sublime Text"
    );

    let policies = fs::read_to_string(root.join(".github/workflows/policies.yml"))?;
    assert!(
        policies
            .contains("cargo test --locked -p vlie-xtask-verify -p vlie-xtask-tests check_python")
    );
    assert!(
        policies.contains("mise run check-python"),
        "policies.yml must run the check-python task"
    );
    Ok(())
}

#[test]
fn no_vlie_xtask_rust_source_launches_python3() -> Result<()> {
    let tools_root = repo_root()?.join("crates/tools");
    let mut stack = vec![
        tools_root.join("vlie-xtask-core/src"),
        tools_root.join("vlie-xtask-verify/src"),
        tools_root.join("vlie-xtask-release/src"),
        tools_root.join("vlie-xtask/src"),
    ];
    let mut offenders = Vec::new();
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir)? {
            let path = entry?.path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            if path.extension().and_then(|e| e.to_str()) != Some("rs") {
                continue;
            }
            let rel = path
                .strip_prefix(&tools_root)?
                .to_string_lossy()
                .replace('\\', "/");
            // `license_headers/tests.rs` only feeds an in-memory Python header
            // byte slice to the SPDX insertion logic; it never spawns Python.
            // `check_python.rs` tests the search for the word itself.
            if matches!(
                rel.as_str(),
                "vlie-xtask-verify/src/license_headers/tests.rs"
                    | "vlie-xtask-verify/src/check_python.rs"
                    | "tests/it/check_python.rs"
            ) {
                continue;
            }
            let text = fs::read_to_string(&path)?;
            if text.contains("python3") || text.contains("#!/usr/bin/env python") {
                offenders.push(rel);
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "vlie-xtask Rust sources must not launch python3: {offenders:?}"
    );
    Ok(())
}
