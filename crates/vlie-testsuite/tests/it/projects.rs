// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Multi-file project gold tests under `tests/projects/` (REQ-8943).
//!
//! Each test reads a project directory's `.java` / `.kt` sources in
//! alphabetical order, assembles them in the embedded-marker format, and runs
//! `lex_parse → hir → infer` against `project.gold`.
//! Regenerate with `UPDATE_EXPECT=1 cargo test --workspace --test meta -- projects::`.

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap fails the test"
)]

use std::path::Path;

use vlie_common::Language;
use vlie_gold::layer::workspace_root;

fn check_project(dir: &Path) {
    let mut paths: Vec<_> = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("read_dir {:?}: {e}", dir))
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| matches!(p.extension().and_then(|e| e.to_str()), Some("java" | "kt")))
        .collect();
    paths.sort();
    assert!(
        !paths.is_empty(),
        "project directory {:?} contains no .java/.kt files",
        dir
    );

    let mut assembled = String::new();
    for path in &paths {
        let name = path.file_name().unwrap().to_str().unwrap();
        assembled.push_str(&format!("// ===== file: {name} =====\n"));
        let content =
            std::fs::read_to_string(path).unwrap_or_else(|e| panic!("read {:?}: {e}", path));
        assembled.push_str(&content);
        if !content.ends_with('\n') {
            assembled.push('\n');
        }
    }

    let primary_lang = match paths.last().unwrap().extension().and_then(|e| e.to_str()) {
        Some("kt") => Language::Kotlin,
        _ => Language::Java,
    };

    let output = vlie_gold::GoldWriter::new(&assembled, "project", primary_lang)
        .lex_parse()
        .hir()
        .infer()
        .finish();
    expect_test::expect_file![dir.join("project.gold")].assert_eq(&output);
}

#[test]
fn java_kotlin_interop() {
    check_project(&workspace_root().join("tests/projects/java-kotlin-interop"));
}

#[test]
fn inherited_members() {
    check_project(&workspace_root().join("tests/projects/inherited-members"));
}

#[test]
fn cross_file_imports() {
    check_project(&workspace_root().join("tests/projects/cross-file-imports"));
}

#[test]
fn mixed_diagnostics() {
    check_project(&workspace_root().join("tests/projects/mixed-diagnostics"));
}
