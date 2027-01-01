// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Crate and file size bounds (SPC-0100):
//!
//! - No production crate under `crates/` may grow past 15,000 production lines
//!   without a documented cohesion exception in
//!   `project/specs/SPC-0100-vlie-architecture.md`.
//! - No handwritten Rust source file under `crates/` may grow past 3,000
//!   production lines.

use std::path::Path;

use vlie_gold::layer::workspace_root;

use crate::sources;

/// Default upper limit for production lines in a single crate.
const CRATE_PROD_LINE_LIMIT: usize = 15_000;

/// Upper limit for production lines in a single handwritten Rust file.
const FILE_PROD_LINE_LIMIT: usize = 3_000;

/// Cohesive production crates explicitly permitted above 15,000 production
/// lines, each documented in `project/specs/SPC-0100-vlie-architecture.md`
/// with its own ceiling.
const DOCUMENTED_CRATE_EXCEPTIONS: &[(&str, usize)] = &[
    ("vlie", 16_500),
    ("vlie-def-model", 17_000),
    ("vlie-lsp-runtime", 18_000),
    ("vlie-resolve", 20_000),
    ("vlie-stubs", 21_000),
];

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

#[test]
fn production_crates_stay_within_size_bounds() {
    let root = workspace_root();
    let tests_crates_root = root.join("tests/crates");
    let arch_spec = sources::read(&root.join("project/specs/SPC-0100-vlie-architecture.md"));

    // Extract the dedicated "Documented cohesion exceptions" section of
    // SPC-0100 so an incidental mention elsewhere cannot satisfy the check.
    let exceptions_section = arch_spec
        .split("- **Documented cohesion exceptions**:")
        .nth(1)
        .expect("SPC-0100 must contain a `Documented cohesion exceptions` section")
        .split("- **When to add, divide, or merge a crate**:")
        .next()
        .expect("SPC-0100 must bound the exceptions section");

    for &(name, _) in DOCUMENTED_CRATE_EXCEPTIONS {
        let marker = format!("`{name}` (cap ");
        assert!(
            exceptions_section.contains(&marker),
            "crate size exception `{name}` is not documented under `Documented cohesion exceptions` in SPC-0100-vlie-architecture.md"
        );
    }

    let mut oversized_crates = Vec::new();
    let mut oversized_files = Vec::new();
    let mut checked_crates = 0usize;

    for dir in sources::all_package_dirs() {
        if dir.starts_with(&tests_crates_root) {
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

        let limit = DOCUMENTED_CRATE_EXCEPTIONS
            .iter()
            .find_map(|&(exc, cap)| (exc == name).then_some(cap))
            .unwrap_or(CRATE_PROD_LINE_LIMIT);
        if crate_lines > limit {
            oversized_crates.push(format!("{name}: {crate_lines} prod lines (limit {limit})"));
        }
    }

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
