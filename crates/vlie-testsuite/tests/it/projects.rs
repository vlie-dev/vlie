// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Multi-file project gold tests under `tests/projects/` (REQ-8943).
//!
//! Discovers every project directory under `tests/projects/`, reads its
//! `.java` / `.kt` / `.kts` sources in alphabetical order, assembles them in
//! the embedded-marker format, and runs `lex_parse → hir → infer` against
//! `project.gold`.
//! Regenerate with `UPDATE_EXPECT=1 cargo test --workspace --test meta -- projects::`.

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap fails the test"
)]

use std::path::Path;

use vlie_common::Language;
use vlie_gold::layer::{discover_projects, fixture_language, workspace_root};

fn check_project(dir: &Path) {
    let mut paths: Vec<_> = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("read_dir {:?}: {e}", dir))
        .map(|entry| {
            entry
                .unwrap_or_else(|e| panic!("read entry in {:?}: {e}", dir))
                .path()
        })
        .filter(|p| fixture_language(p).is_some())
        .collect();
    paths.sort();
    assert!(
        !paths.is_empty(),
        "project directory {:?} contains no Java or Kotlin files",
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

    let primary_lang = fixture_language(paths.last().unwrap()).unwrap_or(Language::Java);

    let output = vlie_gold::GoldWriter::new(&assembled, "project", primary_lang)
        .lex_parse()
        .hir()
        .infer()
        .finish();
    expect_test::expect_file![dir.join("project.gold")].assert_eq(&output);
}

#[test]
fn all_projects_match_gold() {
    let root = workspace_root().join("tests/projects");
    let projects = discover_projects(&root).unwrap_or_else(|errors| {
        panic!(
            "invalid project gold layout under {}:\n{}",
            root.display(),
            errors.join("\n")
        )
    });
    assert!(
        !projects.is_empty(),
        "no project gold directories found under {}",
        root.display()
    );
    for dir in projects {
        check_project(&dir);
    }
}
