// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
use std::process::Output;

use serde_json::Value;

fn dump_cst(dir: &Path, name: &str, text: &str) -> (Output, Option<Value>) {
    let file = dir.join(name);
    std::fs::write(&file, text).expect("write source");
    let output = crate::vlie_command()
        .current_dir(dir)
        .args(["check", "--dump-cst", "--file"])
        .arg(&file)
        .output()
        .expect("failed to run vlie binary");
    let tree = serde_json::from_slice(&output.stdout).ok();
    (output, tree)
}

fn contains_kind(node: &Value, needle: &str) -> bool {
    node["kind"] == needle
        || node["children"]
            .as_array()
            .is_some_and(|c| c.iter().any(|child| contains_kind(child, needle)))
}

/// REQ-3220: the dump is a JSON tree whose root range covers the file.
#[test]
fn dump_cst_prints_a_java_tree_covering_the_file() {
    let dir = tempfile::tempdir().expect("tempdir");
    let text = "class A { String s = \"é\"; }\n";
    let (output, tree) = dump_cst(dir.path(), "A.java", text);
    assert!(output.status.success(), "{output:?}");
    let tree = tree.expect("stdout is JSON");
    assert_eq!(tree["start"], 0);
    assert_eq!(tree["end"], text.len());
    assert!(
        tree["kind"].as_str().is_some_and(|k| k == "SOURCE_FILE"),
        "{}",
        tree["kind"]
    );
    assert!(output.stderr.is_empty(), "no analysis output");
}

/// REQ-3220: syntax errors do not change the exit code and show error nodes.
#[test]
fn dump_cst_exits_zero_and_shows_error_nodes_for_broken_sources() {
    let dir = tempfile::tempdir().expect("tempdir");
    for (name, text) in [
        ("A.java", "class A { int x = ; ) }\n"),
        ("A.kt", "class ) { ] }\n"),
    ] {
        let (output, tree) = dump_cst(dir.path(), name, text);
        assert!(output.status.success(), "{name}: {output:?}");
        let tree = tree.expect("stdout is JSON");
        assert!(contains_kind(&tree, "ERROR"), "{name}: {tree}");
    }
}

/// REQ-3220: `--dump-cst` needs `--file` and rejects the analysis flags.
#[test]
fn dump_cst_rejects_missing_file_and_conflicting_flags() {
    for args in [
        &["check", "--dump-cst"][..],
        &["check", "--dump-cst", "--file", "A.java", "--watch"],
        &[
            "check",
            "--dump-cst",
            "--file",
            "A.java",
            "--output",
            "out.json",
        ],
        &[
            "check",
            "--dump-cst",
            "--file",
            "A.java",
            "--fail-on",
            "error",
        ],
        &[
            "check",
            "--dump-cst",
            "--file",
            "A.java",
            "--min-severity",
            "error",
        ],
        &["check", "--dump-cst", "--file", "A.java", "--limit", "1"],
    ] {
        let output = crate::vlie_command()
            .args(args)
            .output()
            .expect("failed to run vlie binary");
        assert_eq!(output.status.code(), Some(2), "{args:?}");
    }
}

/// REQ-3220: a file that cannot be dumped exits 2 with `Error:` and no stdout.
#[test]
fn dump_cst_failures_exit_two_with_an_error_and_no_output() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("Binary.java"), b"class A { }\0").expect("write");
    std::fs::write(dir.path().join("notes.txt"), "text").expect("write");
    for name in ["Missing.java", "Binary.java", "notes.txt"] {
        let output = crate::vlie_command()
            .current_dir(dir.path())
            .args(["check", "--dump-cst", "--file", name])
            .output()
            .expect("failed to run vlie binary");
        assert_eq!(output.status.code(), Some(2), "{name}");
        assert!(output.stdout.is_empty(), "{name}");
        assert!(
            String::from_utf8_lossy(&output.stderr).starts_with("Error: "),
            "{name}: {output:?}"
        );
    }
}

/// REQ-3220: a very deep tree streams out and tears down without overflowing
/// the stack, and the run still exits 0.
#[test]
fn dump_cst_handles_a_very_long_operator_chain() {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("A.java");
    let chain = vec!["1"; 125_000].join(" + ");
    std::fs::write(&file, format!("class A {{ int x = {chain}; }}\n")).expect("write");
    let output = crate::vlie_command()
        .env("VLIE_STACK_SIZE", "64")
        .args(["check", "--dump-cst", "--file"])
        .arg(&file)
        .output()
        .expect("failed to run vlie binary");
    assert_eq!(output.status.code(), Some(0), "{}", output.status);
    assert!(output.stdout.ends_with(b"]}\n"));
}
