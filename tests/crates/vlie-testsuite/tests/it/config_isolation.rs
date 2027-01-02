// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Every test process has a configuration root of its own, so no test reads
//! the developer's settings.
//!
//! `vlie-test-support` gives one to each executable that links it. A test
//! target that names the crate nowhere doesn't link it, and runs with the
//! caller's `XDG_CONFIG_HOME` without a sign. This check fails, naming the
//! file, when the root file of a test target or a documentation example that
//! rustdoc runs lacks the line that links the crate.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

const LINK: &str = "use vlie_test_support as _;";

/// The directories of the workspace's packages, except the crate that holds
/// the mechanism.
fn packages() -> Vec<PathBuf> {
    crate::sources::all_package_dirs()
        .into_iter()
        .filter(|dir| dir.join("Cargo.toml").is_file() && !dir.ends_with("vlie-test-support"))
        .collect()
}

/// The root files of the targets of `package` that Cargo runs as tests: the
/// ones it finds by their place and the ones the manifest names, without a
/// target the manifest excludes from testing.
fn test_roots(package: &Path) -> BTreeSet<PathBuf> {
    // Crates without inline unit tests produce empty Cargo lib harnesses that
    // cannot read settings; companion `tests/` targets still require isolation.
    let mut source_files = Vec::new();
    if package.join("src").is_dir() {
        rust_files(&package.join("src"), &mut source_files);
    }
    let has_unit_tests = source_files.iter().any(|file| {
        std::fs::read_to_string(file)
            .expect("a source file")
            .lines()
            .map(str::trim)
            .any(|line| line == "#[test]" || line.starts_with("#[tokio::test"))
    });
    let mut roots: BTreeSet<PathBuf> = ["src/lib.rs", "src/main.rs"]
        .map(|file| package.join(file))
        .into_iter()
        .filter(|file| has_unit_tests && file.is_file())
        .collect();
    if let Ok(entries) = std::fs::read_dir(package.join("tests")) {
        for entry in entries {
            let path = entry.expect("a tests entry").path();
            let main = path.join("main.rs");
            if path.extension().is_some_and(|extension| extension == "rs") {
                roots.insert(path);
            } else if main.is_file() {
                roots.insert(main);
            }
        }
    }
    let manifest: toml::Table = std::fs::read_to_string(package.join("Cargo.toml"))
        .expect("a manifest")
        .parse()
        .expect("a manifest is valid TOML");
    for kind in ["bin", "test"] {
        let targets = manifest.get(kind).and_then(toml::Value::as_array);
        for target in targets.into_iter().flatten() {
            let Some(path) = target.get("path").and_then(toml::Value::as_str) else {
                continue;
            };
            if target.get("test").and_then(toml::Value::as_bool) == Some(false) {
                roots.remove(&package.join(path));
            } else if kind == "test" || has_unit_tests {
                roots.insert(package.join(path));
            }
        }
    }
    roots
}

/// The first lines of the documentation examples in `source` that rustdoc
/// runs and that don't link the crate, counted from 1.
fn unlinked_examples(source: &str) -> Vec<usize> {
    let mut found = Vec::new();
    // The line of the open example, whether rustdoc runs it, and whether it
    // links the crate.
    let mut open: Option<(usize, bool, bool)> = None;
    for (index, line) in source.lines().enumerate() {
        let line = line.trim_start();
        let Some(doc) = line
            .strip_prefix("///")
            .or_else(|| line.strip_prefix("//!"))
        else {
            open = None;
            continue;
        };
        let doc = doc.trim();
        if let Some(info) = doc.strip_prefix("```") {
            open = match open {
                None => Some((index + 1, runs(info), false)),
                Some((start, true, false)) => {
                    found.push(start);
                    None
                }
                Some(_) => None,
            };
        } else if let Some((_, _, linked)) = &mut open {
            *linked |= doc.trim_start_matches('#').trim_start() == LINK;
        }
    }
    found
}

/// Whether rustdoc runs an example whose fence carries `info`: the empty one
/// and one with only words that name Rust code to run.
fn runs(info: &str) -> bool {
    info.split([',', ' '])
        .filter(|word| !word.is_empty())
        .all(|word| matches!(word, "rust" | "should_panic") || word.starts_with("edition"))
}

fn rust_files(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("a source directory") {
        let path = entry.expect("a source entry").path();
        if path.is_dir() {
            rust_files(&path, found);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            found.push(path);
        }
    }
}

#[test]
fn every_test_executable_has_a_configuration_root_of_its_own() {
    let mut missing = Vec::new();
    for package in packages() {
        for root in test_roots(&package) {
            let source = std::fs::read_to_string(&root).expect("a target's root file");
            if !source.lines().any(|line| line == LINK) {
                missing.push(root.display().to_string());
            }
        }
        let src_dir = package.join("src");
        if src_dir.is_dir() {
            let mut files = Vec::new();
            rust_files(&src_dir, &mut files);
            for file in files {
                let source = std::fs::read_to_string(&file).expect("a source file");
                for line in unlinked_examples(&source) {
                    missing.push(format!("{}:{line}", file.display()));
                }
            }
        }
    }
    assert!(
        missing.is_empty(),
        "these test targets and documentation examples need `{LINK}`, or they run with the \
         developer's settings:\n    {}",
        missing.join("\n    ")
    );
}

#[test]
fn only_an_example_that_runs_has_to_link_the_crate() {
    let source = "\
/// ```
/// assert!(true);
/// ```
fn unlinked() {}
/// ```rust,should_panic
/// # use vlie_test_support as _;
/// panic!();
/// ```
fn linked() {}
//! ```text
//! no code
//! ```
//! ```ignore
//! not_run();
//! ```
/// ```edition2024
/// run();
/// ```
fn unlinked_too() {}
";
    assert_eq!(unlinked_examples(source), [1, 16]);
}

#[test]
fn test_roots_detects_unlinked_targets_and_skips_testless_libs_or_excluded_bins() {
    let dir = tempfile::tempdir().unwrap();
    let pkg = dir.path();
    std::fs::create_dir_all(pkg.join("src")).unwrap();
    std::fs::create_dir_all(pkg.join("tests/it")).unwrap();
    std::fs::write(
        pkg.join("Cargo.toml"),
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n\n\
         [[bin]]\nname = \"tool\"\npath = \"src/main.rs\"\ntest = false\n",
    )
    .unwrap();
    std::fs::write(pkg.join("src/lib.rs"), "pub fn ok() {}\n").unwrap();
    std::fs::write(pkg.join("src/main.rs"), "fn main() {}\n").unwrap();
    std::fs::write(pkg.join("tests/it/main.rs"), "#[test]\nfn t() {}\n").unwrap();

    // Library has no inline #[test] and bin has test = false, so only tests/it/main.rs is a root.
    let roots = test_roots(pkg);
    assert_eq!(roots, BTreeSet::from([pkg.join("tests/it/main.rs")]));
    let source = std::fs::read_to_string(pkg.join("tests/it/main.rs")).unwrap();
    assert!(!source.lines().any(|line| line == LINK));

    // Adding an inline #[test] makes src/lib.rs a required test root too.
    std::fs::write(pkg.join("src/lib.rs"), "#[test]\nfn inline() {}\n").unwrap();
    let roots = test_roots(pkg);
    assert!(roots.contains(&pkg.join("src/lib.rs")));
    assert!(!roots.contains(&pkg.join("src/main.rs")));
}
