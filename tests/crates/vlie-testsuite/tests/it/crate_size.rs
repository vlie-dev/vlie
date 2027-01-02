// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Crate and file size bounds (SPC-0100):
//!
//! - No production crate under `crates/` may grow past 15,000 production lines
//!   without a documented cohesion exception in
//!   `project/specs/SPC-0100-vlie-architecture.md`.
//! - No handwritten Rust source file under `crates/` may grow past 3,000
//!   production lines.

use std::path::{Path, PathBuf};

use vlie_gold::layer::workspace_root;

use crate::sources;

/// Default upper limit for production lines in a single crate.
const CRATE_PROD_LINE_LIMIT: usize = 15_000;

/// Upper limit for production lines in a single handwritten Rust file.
const FILE_PROD_LINE_LIMIT: usize = 3_000;

/// Cohesive production crates explicitly permitted above 15,000 production
/// lines, each documented in `project/specs/SPC-0100-vlie-architecture.md`
/// with its own ceiling.
const DOCUMENTED_CRATE_EXCEPTIONS: &[(&str, usize)] = &[];

/// Generated source files excluded from the handwritten file size check.
const GENERATED_FILES: &[&str] = &[
    "crates/syntax/vlie-ast-java/src/generated.rs",
    "crates/syntax/vlie-ast-kotlin/src/generated.rs",
];

/// Count production lines in `path`, excluding test-only files and inline
/// `#[cfg(test)]` modules at the bottom of a file.
fn production_lines(path: &Path) -> usize {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    if name == "tests.rs" || name.ends_with("_tests.rs") {
        return 0;
    }
    let rel = path.to_string_lossy().replace('\\', "/");
    if rel.contains("/tests/") || rel.contains("/test_support") {
        return 0;
    }
    let text = sources::read(path);
    count_production_lines(&text)
}

fn count_production_lines(text: &str) -> usize {
    let mut count = 0usize;
    let mut in_cfg_test = false;
    let mut brace_depth: i32 = 0;
    let mut pending_cfg_test = false;

    for line in text.lines() {
        let trimmed = line.trim();
        if in_cfg_test {
            for ch in trimmed.chars() {
                if ch == '{' {
                    brace_depth += 1;
                } else if ch == '}' {
                    brace_depth -= 1;
                    if brace_depth <= 0 {
                        in_cfg_test = false;
                        brace_depth = 0;
                        break;
                    }
                }
            }
            continue;
        }
        if trimmed == "#[cfg(test)]" {
            pending_cfg_test = true;
            continue;
        }
        if pending_cfg_test {
            let is_mod = trimmed.starts_with("mod ")
                || trimmed.starts_with("pub mod ")
                || trimmed.starts_with("pub(crate) mod ")
                || trimmed.starts_with("pub(super) mod ");
            if is_mod && trimmed.ends_with('{') {
                in_cfg_test = true;
                brace_depth = 1;
                pending_cfg_test = false;
                continue;
            }
            if is_mod && trimmed.ends_with(';') {
                pending_cfg_test = false;
                continue;
            }
            if !trimmed.is_empty() && !trimmed.starts_with("#[") && !trimmed.starts_with("//") {
                pending_cfg_test = false;
            }
        }
        count += 1;
    }
    count
}

fn undocumented_crate_exceptions(arch_spec: &str, exceptions: &[(&str, usize)]) -> Vec<String> {
    let Some(after_heading) = arch_spec
        .split("- **Documented cohesion exceptions**:")
        .nth(1)
    else {
        return vec!["SPC-0100 must contain a `Documented cohesion exceptions` section".to_owned()];
    };
    let Some(exceptions_section) = after_heading
        .split("- **When to add, divide, or merge a crate**:")
        .next()
    else {
        return vec!["SPC-0100 must bound the exceptions section".to_owned()];
    };
    let mut undocumented = Vec::new();
    for &(name, _) in exceptions {
        let marker = format!("`{name}` (cap ");
        if !exceptions_section.contains(&marker) {
            undocumented.push(format!(
                "crate size exception `{name}` is not documented under `Documented cohesion exceptions` in SPC-0100-vlie-architecture.md"
            ));
        }
    }
    undocumented
}

fn crate_size_violations(
    root: &Path,
    package_dirs: &[PathBuf],
    tests_crates_root: &Path,
    exceptions: &[(&str, usize)],
) -> (usize, Vec<String>, Vec<String>) {
    let mut oversized_crates = Vec::new();
    let mut oversized_files = Vec::new();
    let mut checked_crates = 0usize;

    for dir in package_dirs {
        if dir.starts_with(tests_crates_root) {
            continue;
        }
        let manifest_path = dir.join("Cargo.toml");
        if !manifest_path.is_file() {
            continue;
        }
        let table: toml::Table = sources::read(&manifest_path)
            .parse()
            .expect("crate Cargo.toml");
        let name = table["package"]["name"].as_str().expect("package name");
        let src = dir.join("src");
        if !src.is_dir() {
            continue;
        }
        checked_crates += 1;

        let mut crate_lines = 0usize;
        for file in sources::rust_files(&src, |_| false) {
            let lines = production_lines(&file);
            crate_lines += lines;
            let rel = file
                .strip_prefix(root)
                .unwrap_or(&file)
                .to_string_lossy()
                .replace('\\', "/");
            if !GENERATED_FILES.contains(&rel.as_str()) && lines > FILE_PROD_LINE_LIMIT {
                oversized_files.push(format!(
                    "{rel}: {lines} lines (limit {FILE_PROD_LINE_LIMIT})"
                ));
            }
        }

        let limit = exceptions
            .iter()
            .find_map(|&(exc, cap)| (exc == name).then_some(cap))
            .unwrap_or(CRATE_PROD_LINE_LIMIT);
        if crate_lines > limit {
            oversized_crates.push(format!("{name}: {crate_lines} prod lines (limit {limit})"));
        }
    }

    (checked_crates, oversized_crates, oversized_files)
}

#[test]
fn production_crates_stay_within_size_bounds() {
    let root = workspace_root();
    let tests_crates_root = root.join("tests/crates");
    let arch_spec = sources::read(&root.join("project/specs/SPC-0100-vlie-architecture.md"));

    let undocumented = undocumented_crate_exceptions(&arch_spec, DOCUMENTED_CRATE_EXCEPTIONS);
    assert!(undocumented.is_empty(), "{}", undocumented.join("\n"));

    let (checked_crates, oversized_crates, oversized_files) = crate_size_violations(
        root,
        &sources::all_package_dirs(),
        &tests_crates_root,
        DOCUMENTED_CRATE_EXCEPTIONS,
    );

    assert!(
        checked_crates >= 90,
        "expected >= 90 workspace production/tool crates (including root `vlie`), checked {checked_crates}"
    );
    assert!(
        oversized_crates.is_empty(),
        "production crates exceeded their production-line limit without an SPC-0100 exception:\n    {}",
        oversized_crates.join("\n    ")
    );
    assert!(
        oversized_files.is_empty(),
        "handwritten Rust files exceeded {FILE_PROD_LINE_LIMIT} production lines:\n    {}",
        oversized_files.join("\n    ")
    );
}

#[test]
fn production_line_counter_excludes_test_modules_and_rejects_oversized_files() {
    let source = "fn prod_a() {}\nfn prod_b() {}\n#[cfg(test)]\nmod tests;\nfn prod_c() {}\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn t() {\n        let _ = 1;\n    }\n}\n";
    assert_eq!(count_production_lines(source), 3);

    let dir = tempfile::tempdir().unwrap();
    let test_file = dir.path().join("foo_tests.rs");
    std::fs::write(&test_file, "fn a() {}\nfn b() {}\n").unwrap();
    assert_eq!(production_lines(&test_file), 0);

    let nested_test = dir.path().join("tests/helper.rs");
    std::fs::create_dir_all(nested_test.parent().unwrap()).unwrap();
    std::fs::write(&nested_test, "fn a() {}\n").unwrap();
    assert_eq!(production_lines(&nested_test), 0);

    let prod_file = dir.path().join("big.rs");
    let oversized = "fn line() {}\n".repeat(FILE_PROD_LINE_LIMIT + 1);
    std::fs::write(&prod_file, &oversized).unwrap();
    assert!(production_lines(&prod_file) > FILE_PROD_LINE_LIMIT);
}

#[test]
fn crate_size_check_rejects_undocumented_exceptions_and_oversized_crates() {
    let synthetic_spec = "\
- **Documented cohesion exceptions**:
  - `vlie-allowed` (cap 20,000): cohesive exception.
- **When to add, divide, or merge a crate**:
  - `vlie-outside` (cap 20,000): incidental mention outside the section.
";
    assert!(undocumented_crate_exceptions(synthetic_spec, &[("vlie-allowed", 20_000)]).is_empty());
    let undoc = undocumented_crate_exceptions(
        synthetic_spec,
        &[("vlie-allowed", 20_000), ("vlie-outside", 20_000)],
    );
    assert_eq!(undoc.len(), 1, "{undoc:?}");
    assert!(undoc[0].contains("vlie-outside"));

    // Six files of 2,600 lines each stay under FILE_PROD_LINE_LIMIT (3,000)
    // while the crate total (15,600) exceeds CRATE_PROD_LINE_LIMIT (15,000).
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let pkg = root.join("crates/vlie-big");
    let src = pkg.join("src");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(
        pkg.join("Cargo.toml"),
        "[package]\nname = \"vlie-big\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    let chunk = "fn line() {}\n".repeat(2_600);
    for idx in 0..6 {
        std::fs::write(src.join(format!("m{idx}.rs")), &chunk).unwrap();
    }

    let (checked, oversized_crates, oversized_files) = crate_size_violations(
        root,
        std::slice::from_ref(&pkg),
        &root.join("tests/crates"),
        &[],
    );
    assert_eq!(checked, 1);
    assert!(oversized_files.is_empty(), "{oversized_files:?}");
    assert_eq!(oversized_crates.len(), 1, "{oversized_crates:?}");
    assert!(oversized_crates[0].contains("vlie-big: 15600 prod lines"));

    let (_, with_exception, _) = crate_size_violations(
        root,
        &[pkg],
        &root.join("tests/crates"),
        &[("vlie-big", 16_000)],
    );
    assert!(with_exception.is_empty(), "{with_exception:?}");
}
