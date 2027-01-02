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
//! - `tests/crates/<crate>-tests/tests/it/file.rs::name`, or the shorthand
//!   `tests/it/file.rs::name`, a test function in the companion crate;
//! - a gold tree such as `tests/layers/cst/`, a directory below one of
//!   [`GOLD_ROOTS`].
//!
//! The test fails, naming the crate and the row, when a test cell names no
//! existing test function or gold directory, and when a crate in [`REQUIRED`]
//! has no section or an empty table. A test function is a `fn` that follows a
//! `#[test]` or `#[tokio::test]` attribute, found by a text scan.

use std::path::{Path, PathBuf};

use vlie_gold::layer::workspace_root;

/// Crates that must carry a `# Testing` section. Each crate's inventory PR
/// adds the crate.
const REQUIRED: &[&str] = &[
    "vlie-lsp-editor-state",
    "vlie-lsp-build-state",
    "vlie-lsp-execution",
    "vlie-lsp-usage-collection",
    "vlie-lsp-delivery",
    "vlie-lsp-disk-changes",
    "vlie-lsp-memory",
    "vlie-lsp-workspace-indexing",
    "vlie",
    "vlie-analysis",
    "vlie-config",
    "vlie-core",
    "vlie-declaration-index",
    "vlie-item-tree",
    "vlie-extension-declarations",
    "vlie-declarations-kotlin",
    "vlie-extension-abi",
    "vlie-extension-starlark",
    "vlie-extension-wasm",
    "vlie-fixtures",
    "vlie-format-document",
    "vlie-formatter",
    "vlie-syntax-check-java",
    "vlie-syntax-check-kotlin",
    "vlie-gold",
    "vlie-inference-bodies",
    "vlie-inference-branch-coverage",
    "vlie-inference-call-completion",
    "vlie-inference-expression-disambiguation",
    "vlie-inference-flow-attribution",
    "vlie-inference-lowering-facts",
    "vlie-ipc",
    "vlie-lsp",
    "vlie-mcp",
    "vlie-oracle",
    "vlie-parse-queries",
    "vlie-real-project-corpus",
    "vlie-source-conformance-corpus",
    "vlie-sync-dispatch",
    "vlie-name-resolution",
    "vlie-declaration-resolution",
    "vlie-source-index",
    "vlie-salsa",
    "vlie-script",
    "vlie-script-api",
    "vlie-script-execution",
    "vlie-ide-change-signature",
    "vlie-ide-completion",
    "vlie-ide-declaration-rendering",
    "vlie-ide-decorations",
    "vlie-ide-diagnostic-reports",
    "vlie-ide-edit",
    "vlie-ide-invalidation",
    "vlie-ide-navigation-targets",
    "vlie-ide-code-actions",
    "vlie-ide-rename",
    "vlie-ide-semantic-tokens",
    "vlie-ide-symbol-queries",
    "vlie-ide-workspace-indexes",
    "vlie-store",
    "vlie-binary-archives",
    "vlie-binary-declarations",
    "vlie-class-file",
    "vlie-library-index",
    "vlie-metadata-kotlin",
    "vlie-test-mocks",
    "vlie-test-support",
    "vlie-testsuite",
    "vlie-type-model",
    "vlie-vfs",
    "vlie-workspace",
    "vlie-workspace-extensions",
    "vlie-workspace-git",
    "vlie-workspace-writes",
    "vlie-agent-setup",
    "vlie-ide-symbol-search",
    "vlie-ide-text-search",
    "vlied",
    "vlied-check",
    "vlied-edit-commands",
    "vlied-engine",
    "vlied-format",
    "vlied-logging",
    "vlied-watch",
    "vlied-navigation",
    "vlied-output",
    "vlied-script-commands",
    "vlied-transport",
    "vlie-xtask",
    "vlie-xtask-core",
    "vlie-xtask-editor-checks",
    "vlie-xtask-guide",
    "vlie-xtask-release",
    "vlie-xtask-test-stores",
    "vlie-xtask-verify",
];

/// The directories whose subdirectories are gold trees.
const GOLD_ROOTS: &[&str] = &[
    "tests/layers/",
    "tests/diagnostics/",
    "tests/pipeline/",
    "tests/projects/",
    "tests/commands/",
];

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
    if rows.is_empty() {
        return Err("the `# Testing` table has no rows".to_string());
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
/// and blank lines between. Attributes may span multiple lines.
fn has_test_fn(source: &str, name: &str) -> bool {
    let signature = format!("fn {name}(");
    let mut pending = false;
    let mut in_attribute = false;
    for line in source.lines().map(str::trim) {
        let attribute_ends = line.rsplit_once(']').is_some_and(|(_, rest)| {
            let rest = rest.trim_start();
            rest.is_empty() || rest.starts_with("//")
        });
        if in_attribute {
            in_attribute = !attribute_ends;
        } else if line.starts_with("#[") {
            pending |= line == "#[test]" || line.starts_with("#[tokio::test");
            in_attribute = !attribute_ends;
        } else if pending && line.contains(&signature) {
            return true;
        } else if pending && !(line.is_empty() || line.starts_with("//")) {
            pending = false;
        }
    }
    false
}

/// The file that holds the module `segments` name, walking `src/` from the
/// crate root: each segment is `<dir>/<segment>.rs` or `<dir>/<segment>/mod.rs`
/// while one exists. The segments after the last file must be inline `mod`
/// blocks of that file.
fn module_file(root_file: &Path, segments: &[&str]) -> Result<PathBuf, String> {
    let mut file = root_file.to_path_buf();
    let mut dir = root_file
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_default();
    for (index, segment) in segments.iter().enumerate() {
        let flat = dir.join(format!("{segment}.rs"));
        let nested = dir.join(segment).join("mod.rs");
        if flat.is_file() {
            dir = dir.join(segment);
            file = flat;
        } else if nested.is_file() {
            dir = dir.join(segment);
            file = nested;
        } else {
            let source = std::fs::read_to_string(&file)
                .map_err(|error| format!("`{}` cannot be read: {error}", file.display()))?;
            for inline in &segments[index..] {
                if !declares_module(&source, inline) {
                    return Err(format!(
                        "no module `{inline}` in `{}` or a file beside it",
                        file.display()
                    ));
                }
            }
            return Ok(file);
        }
    }
    Ok(file)
}

/// Whether `source` declares the inline module `name`.
fn declares_module(source: &str, name: &str) -> bool {
    let header = format!("mod {name}");
    source.lines().map(str::trim).any(|line| {
        line.strip_prefix("pub ")
            .or_else(|| {
                let (_, after_visibility) = line.strip_prefix("pub(")?.split_once(')')?;
                Some(after_visibility.trim_start())
            })
            .unwrap_or(line)
            .strip_prefix(&header)
            .is_some_and(|rest| rest.trim_start().starts_with('{'))
    })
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
        let gold = GOLD_ROOTS
            .iter()
            .any(|root| test.starts_with(root) && test.len() > root.len());
        return if gold && !test.contains("..") && workspace.join(test).is_dir() {
            Ok(())
        } else {
            Err(format!(
                "`{test}` is not a directory below a gold root ({GOLD_ROOTS:?})"
            ))
        };
    }
    if test.starts_with("fuzz/fuzz_targets/") && test.ends_with(".rs") && !test.contains("..") {
        let file = workspace.join(test);
        let source = std::fs::read_to_string(&file)
            .map_err(|error| format!("`{}` cannot be read: {error}", file.display()))?;
        return if source.contains("fuzz_target!(") {
            Ok(())
        } else {
            Err(format!(
                "`{}` holds no `fuzz_target!` macro",
                file.display()
            ))
        };
    }
    let (location, name) = test
        .rsplit_once("::")
        .ok_or_else(|| format!("`{test}` is neither `path::name` nor a gold tree"))?;
    let file = if location.ends_with(".rs") {
        let direct = crate_dir.join(location);
        if direct.is_file() {
            direct
        } else {
            let pkg_name = crate_dir
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("vlie");
            let companion = workspace
                .join("tests/crates")
                .join(format!("{pkg_name}-tests"))
                .join(location);
            let root_it = location
                .strip_prefix("../../tests/it/")
                .or_else(|| location.strip_prefix("tests/it/"))
                .map(|rest| {
                    workspace
                        .join("tests/crates/vlie-tests/tests/it")
                        .join(rest)
                });
            let ws_rel = workspace.join(location);
            if companion.is_file() {
                companion
            } else if ws_rel.is_file() {
                ws_rel
            } else if let Some(candidate) = root_it.filter(|p| p.is_file()) {
                candidate
            } else {
                direct
            }
        }
    } else {
        let segments: Vec<&str> = location.split("::").collect();
        module_file(root_file, &segments)?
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
fn check_crate(name: &str, crate_dir: &Path, workspace: &Path, required: bool) -> Vec<String> {
    let root_file = ["src/lib.rs", "src/main.rs"]
        .iter()
        .map(|file| crate_dir.join(file))
        .find(|path| path.is_file());
    let Some(root_file) = root_file else {
        return vec![format!("{name}: no src/lib.rs or src/main.rs")];
    };
    let source = match std::fs::read_to_string(&root_file) {
        Ok(source) => source,
        Err(error) => {
            return vec![format!(
                "{name}: `{}` cannot be read: {error}",
                root_file.display()
            )];
        }
    };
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
    let mut crates: Vec<(String, PathBuf)> = crate::sources::all_package_dirs()
        .into_iter()
        .filter(|path| path.join("Cargo.toml").is_file())
        .filter_map(|path| {
            let manifest: toml::Table = std::fs::read_to_string(path.join("Cargo.toml"))
                .ok()?
                .parse()
                .ok()?;
            let name = manifest["package"]["name"].as_str()?.to_owned();
            // Companion crates under tests/crates/*-tests document the tests
            // in the production owner's inventory, including src/ unit modules.
            if name.ends_with("-tests") {
                return None;
            }
            Some((name, path))
        })
        .collect();
    crates.sort();
    let mut problems = Vec::new();
    for (name, crate_dir) in &crates {
        problems.extend(check_crate(
            name,
            crate_dir,
            workspace,
            REQUIRED.contains(&name.as_str()),
        ));
    }
    for required in REQUIRED {
        if !crates.iter().any(|(name, _)| name == required) {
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
    struct Scratch(tempfile::TempDir);

    impl Scratch {
        fn new(lexer: &str) -> Self {
            let scratch = tempfile::tempdir().expect("a directory");
            let dir = scratch.path();
            std::fs::create_dir_all(dir.join("src")).expect("creating src");
            std::fs::create_dir_all(dir.join("tests/it")).expect("creating tests/it");
            std::fs::write(dir.join("Cargo.toml"), "").expect("writing manifest");
            std::fs::write(dir.join("src/lib.rs"), ROOT_DOC).expect("writing lib.rs");
            std::fs::write(dir.join("src/lexer.rs"), lexer).expect("writing lexer.rs");
            std::fs::write(dir.join("tests/it/cases.rs"), "#[test]\nfn agrees() {}\n")
                .expect("writing cases.rs");
            Self(scratch)
        }

        fn path(&self) -> &Path {
            self.0.path()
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
        let multiline = "#[should_panic(\n    expected = \"message\"\n)]\nfn a() {}\n";
        assert!(has_test_fn(&format!("#[test]\n{multiline}"), "a"));
        assert!(has_test_fn(
            "#[test]\n#[should_panic] // reason\nfn a() {}\n",
            "a"
        ));
        assert!(!has_test_fn(multiline, "a"));
        assert!(!has_test_fn(
            &format!("#[test]\n{multiline}fn b() {{}}\n"),
            "b"
        ));
        assert!(!has_test_fn("fn a() {}\n", "a"));
        assert!(!has_test_fn("#[test]\nfn b() {}\nfn a() {}\n", "a"));
        assert!(!has_test_fn("#[test]\nfn ab() {}\n", "a"));
    }

    #[test]
    fn a_matching_inventory_passes() {
        let scratch = Scratch::new(LEXER);
        let problems = check_crate("vlie", scratch.path(), workspace_root(), true);
        assert!(problems.is_empty(), "{problems:?}");
    }

    #[test]
    fn a_renamed_test_fails_naming_the_row() {
        let scratch = Scratch::new(&LEXER.replace("keeps_every_token", "keeps_tokens"));
        let problems = check_crate("scratch", scratch.path(), workspace_root(), true);
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(
            problems[0].contains("A token is never dropped")
                && problems[0].contains("keeps_every_token"),
            "{problems:?}"
        );
    }

    #[test]
    fn a_missing_gold_tree_fails() {
        let scratch = Scratch::new(LEXER);
        assert!(
            check_test_cell(
                scratch.path(),
                &scratch.path().join("src/lib.rs"),
                workspace_root(),
                "tests/layers/cst/"
            )
            .is_ok()
        );
        assert!(
            check_test_cell(
                scratch.path(),
                &scratch.path().join("src/lib.rs"),
                workspace_root(),
                "tests/layers/no-such-tree/"
            )
            .is_err()
        );
    }

    #[test]
    fn module_paths_resolve_through_files_and_inline_modules() {
        let scratch = Scratch::new(LEXER);
        let src = scratch.path().join("src");
        let lib = src.join("lib.rs");
        std::fs::create_dir_all(src.join("server")).expect("creating server/");
        std::fs::create_dir_all(src.join("nested")).expect("creating nested/");
        let test = "#[test]\nfn works() {}\n";
        std::fs::write(src.join("server.rs"), "#[cfg(test)]\nmod tests;\n").expect("server.rs");
        std::fs::write(src.join("server/tests.rs"), test).expect("server/tests.rs");
        std::fs::write(src.join("nested/mod.rs"), "mod tests {\n}\n").expect("nested/mod.rs");
        std::fs::write(src.join("tests.rs"), test).expect("tests.rs");
        let check = |path: &str| check_test_cell(scratch.path(), &lib, workspace_root(), path);
        assert!(
            check("server::tests::works").is_ok(),
            "out-of-line tests.rs"
        );
        assert!(check("tests::works").is_ok(), "crate-root tests module");
        assert!(
            check("lexer::tests::keeps_every_token").is_ok(),
            "inline module"
        );
        for visibility in [
            "",
            "pub ",
            "pub(crate) ",
            "pub(super) ",
            "pub(self) ",
            "pub(in crate::nested) ",
        ] {
            std::fs::write(
                src.join("nested/mod.rs"),
                format!("{visibility}mod tests {{\n#[test]\nfn inner() {{}}\n}}\n"),
            )
            .expect("nested/mod.rs");
            assert!(
                check("nested::tests::inner").is_ok(),
                "mod.rs with inline tests and visibility {visibility:?}"
            );
        }
        assert!(
            check("lexer::gone::tests::keeps_every_token").is_err(),
            "removed module"
        );
        assert!(
            check("server::gone::works").is_err(),
            "removed module below a file"
        );
    }

    #[test]
    fn tokio_tests_are_tests() {
        assert!(has_test_fn("#[tokio::test]\nasync fn a() {}\n", "a"));
        assert!(has_test_fn(
            "#[tokio::test(flavor = \"multi_thread\")]\nasync fn a() {}\n",
            "a"
        ));
        assert!(has_test_fn(
            "#[tokio::test(\n    flavor = \"multi_thread\"\n)]\nasync fn a() {}\n",
            "a"
        ));
    }

    #[test]
    fn only_gold_trees_count_as_gold_directories() {
        let scratch = Scratch::new(LEXER);
        let lib = scratch.path().join("src/lib.rs");
        for path in ["tests/layers/cst/", "tests/commands/check/"] {
            std::fs::create_dir_all(scratch.path().join(path)).unwrap();
            assert!(
                check_test_cell(scratch.path(), &lib, scratch.path(), path).is_ok(),
                "{path}"
            );
        }
        std::fs::create_dir(scratch.path().join("crates")).unwrap();
        for path in [
            "src/",
            "crates/",
            "tests/",
            "tests/layers/",
            "tests/commands/",
            "tests/commands/missing/",
            "tests/commands/check/../",
        ] {
            assert!(
                check_test_cell(scratch.path(), &lib, scratch.path(), path).is_err(),
                "{path}"
            );
        }
    }

    #[test]
    fn an_empty_table_and_an_unreadable_root_are_problems() {
        let header = "//! # Testing\n//!\n//! | Invariant | Category (REQ-9420) | Requirement | Test |\n//! | - | - | - | - |\n";
        assert!(
            parse_testing_section(header)
                .expect("the section exists")
                .is_err()
        );
        let scratch = Scratch::new(LEXER);
        std::fs::write(scratch.path().join("src/lib.rs"), [0xff, 0xfe]).expect("writing lib.rs");
        assert_eq!(
            check_crate("scratch", scratch.path(), workspace_root(), false).len(),
            1
        );
    }

    #[test]
    fn a_fuzz_target_path_is_verified() {
        let scratch = Scratch::new(LEXER);
        let lib = scratch.path().join("src/lib.rs");
        assert!(
            check_test_cell(
                scratch.path(),
                &lib,
                workspace_root(),
                "fuzz/fuzz_targets/class_reader.rs"
            )
            .is_ok()
        );
        assert!(
            check_test_cell(
                scratch.path(),
                &lib,
                workspace_root(),
                "fuzz/fuzz_targets/no_such_target.rs"
            )
            .is_err()
        );
    }

    #[test]
    fn a_required_crate_without_a_section_fails() {
        let scratch = Scratch::new(LEXER);
        std::fs::write(scratch.path().join("src/lib.rs"), "//! A crate.\n")
            .expect("writing lib.rs");
        assert_eq!(
            check_crate("scratch", scratch.path(), workspace_root(), true).len(),
            1
        );
        assert!(check_crate("scratch", scratch.path(), workspace_root(), false).is_empty());
    }
}
