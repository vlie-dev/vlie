// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};

use vlie_test_mocks::xtask_files::MemoryFiles;
use vlie_xtask_core::workspace::{find_workspace_in, universal_newlines};

#[test]
fn a_checkout_root_beats_a_nested_workspace() {
    let mut files = MemoryFiles::default();
    files.insert(
        PathBuf::from("repo/crates/tools/vlie-xtask/Cargo.toml"),
        "[package]",
    );
    files.insert(PathBuf::from("repo/fuzz/Cargo.toml"), "[workspace]\n");
    assert_eq!(
        find_workspace_in(&files, Path::new("repo/fuzz/src/file.rs")),
        Some("repo".into())
    );
}

#[test]
fn workspace_discovery_requires_a_workspace_table() {
    let mut files = MemoryFiles::default();
    files.insert(PathBuf::from("outer/Cargo.toml"), "  [workspace]  \n");
    files.insert(
        PathBuf::from("outer/project/Cargo.toml"),
        "# [workspace]\n[package]\nname = 'project'",
    );
    assert_eq!(
        find_workspace_in(&files, Path::new("outer/project/src")),
        Some("outer".into())
    );
    assert_eq!(find_workspace_in(&files, Path::new("absent")), None);
}

#[test]
fn universal_newlines_handles_all_three_line_endings() {
    for (input, expected) in [
        ("", ""),
        ("one", "one"),
        ("a\rb\r\nc\nd\r", "a\nb\nc\nd\n"),
        ("\r\r\n", "\n\n"),
        ("café\r\n", "café\n"),
    ] {
        let output = universal_newlines(input);
        assert_eq!(output, expected);
        assert_eq!(universal_newlines(&output), expected);
    }
}
