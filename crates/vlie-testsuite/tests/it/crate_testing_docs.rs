// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The crate testing inventory check: every row of a crate's `# Testing` table
//! names a test that exists (REQ-9464).
//!
//! A crate lists the invariants its unit tests guard in a `# Testing` section
//! of its root module doc (`src/lib.rs`, or `src/main.rs` for a binary-only
//! crate). The section holds a table whose columns are
//! `| Invariant | Category (REQ-9420) | Requirement | Test |`. The test cell
//! names one of:
//!
//! - `module::tests::name`, a test function in the crate's `src/` tree whose
//!   module path maps to a file;
//! - `tests/it/file.rs::name`, a test function in a file of the crate;
//! - a gold tree such as `tests/layers/cst/`, a directory under the workspace
//!   root.
//!
//! The test fails, naming the crate and the row, when a test cell names no
//! existing test function or gold directory, and when a crate in [`REQUIRED`]
//! has no section. A test function is a `fn` that follows a `#[test]`
//! attribute, found by a text scan.

use std::path::{Path, PathBuf};

use vlie_gold::layer::workspace_root;

/// Crates that must carry a `# Testing` section. Each crate's inventory PR
/// adds the crate.
const REQUIRED: &[&str] = &[];

/// One row of a `# Testing` table.
#[derive(Debug, PartialEq, Eq)]
struct Row {
    invariant: String,
    category: String,
    requirement: String,
    test: String,
}

/// The rows of the `# Testing` table in a root module's `//!` doc, or `None`
/// when the doc has no such section.
///
/// The section runs from the `# Testing` heading to the next heading of the
/// same level. Rows are the table lines after the header and its separator.
fn parse_testing_section(source: &str) -> Option<Result<Vec<Row>, String>> {
    let mut in_section = false;
    let mut found = false;
    let mut table_lines: Vec<&str> = Vec::new();
    for line in source.lines() {
        let Some(doc) = line.trim_start().strip_prefix("//!") else {
            if found {
                break;
            }
            continue;
        };
        let doc = doc.strip_prefix(' ').unwrap_or(doc);
        if doc.starts_with("# ") || doc == "#" {
            in_section = doc.trim() == "# Testing";
            found |= in_section;
            continue;
        }
        if in_section && doc.trim_start().starts_with('|') {
            table_lines.push(doc.trim());
        }
    }
    if !found {
        return None;
    }
    Some(rows_of(&table_lines))
}

/// Parses the table lines: a header, a separator, then one row per line.
fn rows_of(lines: &[&str]) -> Result<Vec<Row>, String> {
    let [header, separator, body @ ..] = lines else {
        return Err("the `# Testing` section has no table".to_string());
    };
    let header_cells = cells(header);
    let expected = ["Invariant", "Category (REQ-9420)", "Requirement", "Test"];
    if header_cells != expected {
        return Err(format!(
            "the table header is {header_cells:?}, expected {expected:?}"
        ));
    }
    if !cells(separator)
        .iter()
        .all(|cell| !cell.is_empty() && cell.chars().all(|c| matches!(c, '-' | ':')))
    {
        return Err(format!("`{separator}` is not the header separator"));
    }
    let mut rows = Vec::new();
    for line in body {
        let cells = cells(line);
        let [invariant, category, requirement, test] = cells.as_slice() else {
            return Err(format!("the row `{line}` has {} cells, not 4", cells.len()));
        };
        rows.push(Row {
            invariant: invariant.to_string(),
            category: category.to_string(),
            requirement: requirement.to_string(),
            test: test.trim_matches('`').to_string(),
        });
    }
    Ok(rows)
}

/// The trimmed cells of a table line, without the outer pipes.
fn cells(line: &str) -> Vec<&str> {
    let inner = line.trim().trim_start_matches('|').trim_end_matches('|');
    inner.split('|').map(str::trim).collect()
}

/// Whether `source` holds a test function named `name`: a `fn name` that
/// follows a `#[test]` attribute, with only further attributes, doc comments
/// and blank lines between.
fn has_test_fn(source: &str, name: &str) -> bool {
    let signature = format!("fn {name}(");
    let mut pending = false;
    for line in source.lines().map(str::trim) {
        if line == "#[test]" {
            pending = true;
        } else if pending && line.contains(&signature) {
            return true;
        } else if pending && !(line.is_empty() || line.starts_with("#[") || line.starts_with("//"))
        {
            pending = false;
        }
    }
    false
}

/// The file a module path inside `src/` maps to, trying `a/b.rs` and
/// `a/b/mod.rs` for the longest prefix of `segments` that names a file and
/// falling back to the crate root.
fn module_file(crate_dir: &Path, root_file: &Path, segments: &[&str]) -> PathBuf {
    let src = crate_dir.join("src");
    for len in (1..=segments.len()).rev() {
        let base = segments[..len].join("/");
        for candidate in [format!("{base}.rs"), format!("{base}/mod.rs")] {
            let path = src.join(candidate);
            if path.is_file() {
                return path;
            }
        }
    }
    root_file.to_path_buf()
}

/// Why a row's test cell names nothing that exists, or `Ok` when it does.
fn check_test_cell(
    crate_dir: &Path,
    root_file: &Path,
    workspace: &Path,
    test: &str,
) -> Result<(), String> {
    if test.is_empty() || test == "—" {
        return Err("the test cell is empty".to_string());
    }
    if test.ends_with('/') {
        return if workspace.join(test).is_dir() {
            Ok(())
        } else {
            Err(format!("the gold tree `{test}` is not a directory"))
        };
    }
    let (location, name) = test
        .rsplit_once("::")
        .ok_or_else(|| format!("`{test}` is neither `path::name` nor a gold tree"))?;
    let file = if location.ends_with(".rs") {
        crate_dir.join(location)
    } else {
        let mut segments: Vec<&str> = location.split("::").collect();
        if segments.last() == Some(&"tests") {
            segments.pop();
        }
        module_file(crate_dir, root_file, &segments)
    };
    let source = std::fs::read_to_string(&file)
        .map_err(|error| format!("`{}` cannot be read: {error}", file.display()))?;
    if has_test_fn(&source, name) {
        Ok(())
    } else {
        Err(format!(
            "`{}` holds no test function `{name}`",
            file.display()
        ))
    }
}

/// Every problem in one crate's inventory, one message per row.
fn check_crate(crate_dir: &Path, workspace: &Path, required: bool) -> Vec<String> {
    let name = crate_dir
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let root_file = ["src/lib.rs", "src/main.rs"]
        .iter()
        .map(|file| crate_dir.join(file))
        .find(|path| path.is_file());
    let Some(root_file) = root_file else {
        return vec![format!("{name}: no src/lib.rs or src/main.rs")];
    };
    let source = std::fs::read_to_string(&root_file).unwrap_or_default();
    match parse_testing_section(&source) {
        None if required => vec![format!("{name}: no `# Testing` section in its root module")],
        None => Vec::new(),
        Some(Err(problem)) => vec![format!("{name}: {problem}")],
        Some(Ok(rows)) => rows
            .iter()
            .filter_map(|row| {
                check_test_cell(crate_dir, &root_file, workspace, &row.test)
                    .err()
                    .map(|problem| {
                        format!(
                            "{name}: row `{}` ({}, {}): {problem}",
                            row.invariant, row.category, row.requirement
                        )
                    })
            })
            .collect(),
    }
}

#[test]
fn every_testing_row_names_an_existing_test() {
    let workspace = workspace_root();
    let mut crates: Vec<PathBuf> = std::fs::read_dir(workspace.join("crates"))
        .expect("reading crates/")
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|path| path.join("Cargo.toml").is_file())
        .collect();
    crates.sort();
    let mut problems = Vec::new();
    for crate_dir in &crates {
        let name = crate_dir.file_name().and_then(|n| n.to_str()).unwrap_or("");
        problems.extend(check_crate(crate_dir, workspace, REQUIRED.contains(&name)));
    }
    for required in REQUIRED {
        if !crates.iter().any(|dir| dir.ends_with(required)) {
            problems.push(format!("{required}: listed in REQUIRED but no such crate"));
        }
    }
    assert!(
        problems.is_empty(),
        "crate testing inventories name tests that do not exist:\n{}",
        problems.join("\n")
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOT_DOC: &str = "\
//! A crate.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | A token is never dropped | property | REQ-0001 | `lexer::tests::keeps_every_token` |
//! | Fixtures agree | pure algorithm | — | `tests/it/cases.rs::agrees` |
//!
//! # Other
//!
//! | not | a | row | here |
pub fn f() {}
";

    /// A scratch crate on disk, removed on drop.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(label: &str, lexer: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "vlie-crate-testing-docs-{}-{label}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(dir.join("src")).expect("creating src");
            std::fs::create_dir_all(dir.join("tests/it")).expect("creating tests/it");
            std::fs::write(dir.join("Cargo.toml"), "").expect("writing manifest");
            std::fs::write(dir.join("src/lib.rs"), ROOT_DOC).expect("writing lib.rs");
            std::fs::write(dir.join("src/lexer.rs"), lexer).expect("writing lexer.rs");
            std::fs::write(dir.join("tests/it/cases.rs"), "#[test]\nfn agrees() {}\n")
                .expect("writing cases.rs");
            Self(dir)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const LEXER: &str =
        "#[cfg(test)]\nmod tests {\n    #[test]\n    fn keeps_every_token() {}\n}\n";

    #[test]
    fn parses_the_rows_of_the_testing_section_only() {
        let rows = parse_testing_section(ROOT_DOC)
            .expect("the section exists")
            .expect("the table parses");
        assert_eq!(
            rows,
            vec![
                Row {
                    invariant: "A token is never dropped".into(),
                    category: "property".into(),
                    requirement: "REQ-0001".into(),
                    test: "lexer::tests::keeps_every_token".into(),
                },
                Row {
                    invariant: "Fixtures agree".into(),
                    category: "pure algorithm".into(),
                    requirement: "—".into(),
                    test: "tests/it/cases.rs::agrees".into(),
                },
            ]
        );
    }

    #[test]
    fn a_doc_without_the_section_has_no_inventory() {
        assert!(parse_testing_section("//! A crate.\n//!\n//! # Other\n").is_none());
    }

    #[test]
    fn a_malformed_table_is_reported() {
        let wrong_header = "//! # Testing\n//!\n//! | A | B |\n//! | - | - |\n";
        assert!(
            parse_testing_section(wrong_header)
                .expect("the section exists")
                .is_err()
        );
        let short_row = "//! # Testing\n//!\n//! | Invariant | Category (REQ-9420) | Requirement | Test |\n//! | - | - | - | - |\n//! | only | three | cells |\n";
        assert!(
            parse_testing_section(short_row)
                .expect("the section exists")
                .is_err()
        );
    }

    #[test]
    fn a_test_function_needs_its_test_attribute() {
        assert!(has_test_fn("#[test]\nfn a() {}\n", "a"));
        assert!(has_test_fn("#[test]\n#[should_panic]\nfn a() {}\n", "a"));
        assert!(!has_test_fn("fn a() {}\n", "a"));
        assert!(!has_test_fn("#[test]\nfn b() {}\nfn a() {}\n", "a"));
        assert!(!has_test_fn("#[test]\nfn ab() {}\n", "a"));
    }

    #[test]
    fn a_matching_inventory_passes() {
        let scratch = Scratch::new("matching", LEXER);
        let problems = check_crate(&scratch.0, workspace_root(), true);
        assert!(problems.is_empty(), "{problems:?}");
    }

    #[test]
    fn a_renamed_test_fails_naming_the_row() {
        let scratch = Scratch::new(
            "renamed",
            &LEXER.replace("keeps_every_token", "keeps_tokens"),
        );
        let problems = check_crate(&scratch.0, workspace_root(), true);
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(
            problems[0].contains("A token is never dropped")
                && problems[0].contains("keeps_every_token"),
            "{problems:?}"
        );
    }

    #[test]
    fn a_missing_gold_tree_fails() {
        let scratch = Scratch::new("gold", LEXER);
        assert!(
            check_test_cell(
                &scratch.0,
                &scratch.0.join("src/lib.rs"),
                workspace_root(),
                "tests/layers/cst/"
            )
            .is_ok()
        );
        assert!(
            check_test_cell(
                &scratch.0,
                &scratch.0.join("src/lib.rs"),
                workspace_root(),
                "tests/layers/no-such-tree/"
            )
            .is_err()
        );
    }

    #[test]
    fn a_required_crate_without_a_section_fails() {
        let scratch = Scratch::new("required", LEXER);
        std::fs::write(scratch.0.join("src/lib.rs"), "//! A crate.\n").expect("writing lib.rs");
        assert_eq!(check_crate(&scratch.0, workspace_root(), true).len(), 1);
        assert!(check_crate(&scratch.0, workspace_root(), false).is_empty());
    }
}
