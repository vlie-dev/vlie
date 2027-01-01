// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie::cli::{OutputFormat, QueryWorkspace};
use vlied::rename_cli::*;

#[test]
fn run_returns_exit_2_for_non_directory_root() {
    let _cache = crate::engine_test_cache();
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("no-such-workspace");
    let code = run(
        "Foo",
        "Bar",
        false,
        false,
        QueryWorkspace {
            root: missing,
            no_sync: true,
        },
        Options {
            config: None,
            quiet: true,
            format: OutputFormat::Text,
            stderr_terminal: false,
        },
    );
    assert_eq!(code, 2);
}

/// REQ-8853: the configuration above a linked workspace applies to a
/// rename too, so a malformed one refuses it.
#[cfg(unix)]
#[test]
fn run_reads_the_configuration_above_a_linked_root() {
    let _cache = crate::engine_test_cache();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    let links = dir.path().join("links");
    std::fs::create_dir(&root).unwrap();
    std::fs::create_dir(&links).unwrap();
    std::fs::write(root.join("A.java"), "class A {}\n").unwrap();
    let link = links.join("link");
    std::os::unix::fs::symlink(&root, &link).unwrap();
    let rename = || {
        let workspace = QueryWorkspace {
            root: link.clone(),
            no_sync: true,
        };
        let options = Options {
            config: None,
            quiet: true,
            format: OutputFormat::Text,
            stderr_terminal: false,
        };
        run("A.java::A", "B", false, false, workspace, options)
    };
    assert_eq!(rename(), 0);
    std::fs::write(links.join(".vlie.toml"), "not toml").unwrap();
    assert_eq!(rename(), 2);
}
