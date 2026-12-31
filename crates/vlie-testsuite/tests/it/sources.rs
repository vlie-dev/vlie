// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The workspace's Rust source files, for the checks that read them.
//!
//! A check that reads no file finds no problem, so a directory that can't be
//! read, or holds no source file, fails the check.

use std::path::{Path, PathBuf};

use vlie_gold::layer::workspace_root;

/// Every `.rs` file under `dir`, sorted, without the ones below a directory
/// that `skip` holds for.
///
/// # Panics
///
/// Panics when a directory can't be read or no file is found.
pub(crate) fn rust_files(dir: &Path, skip: impl Fn(&Path) -> bool) -> Vec<PathBuf> {
    let files = any_rust_files(dir, skip);
    assert!(!files.is_empty(), "no Rust source under {}", dir.display());
    files
}

/// [`rust_files`] of a directory that may hold none, such as a crate's
/// `tests/` with fixtures alone.
///
/// # Panics
///
/// Panics when a directory can't be read.
pub(crate) fn any_rust_files(dir: &Path, skip: impl Fn(&Path) -> bool) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(current) = pending.pop() {
        let entries = std::fs::read_dir(&current)
            .and_then(|entries| entries.collect::<std::io::Result<Vec<_>>>())
            .unwrap_or_else(|error| panic!("cannot read {}: {error}", current.display()));
        for path in entries.into_iter().map(|entry| entry.path()) {
            if path.is_dir() {
                if !skip(&path) {
                    pending.push(path);
                }
            } else if path.extension().is_some_and(|e| e == "rs") {
                files.push(path);
            }
        }
    }
    files.sort();
    files
}

/// Every `.rs` file under the `src/` of a crate in `crates/`, sorted, without
/// the ones below a directory that `skip` holds for.
///
/// # Panics
///
/// Panics as [`rust_files`] does, for `crates/` too.
pub(crate) fn crate_sources(skip: impl Fn(&Path) -> bool) -> Vec<PathBuf> {
    let crates = workspace_root().join("crates");
    let mut files = Vec::new();
    for entry in std::fs::read_dir(&crates).expect("crates/ is readable") {
        let src = entry
            .expect("a crates/ entry is readable")
            .path()
            .join("src");
        if src.is_dir() {
            files.extend(rust_files(&src, &skip));
        }
    }
    assert!(!files.is_empty(), "no crate under {}", crates.display());
    files.sort();
    files
}

/// The text of the source file at `path`.
///
/// # Panics
///
/// Panics when it can't be read.
pub(crate) fn read(path: &Path) -> String {
    std::fs::read_to_string(path)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()))
}

#[test]
#[should_panic(expected = "cannot read")]
fn a_missing_source_directory_fails() {
    let dir = tempfile::tempdir().expect("a directory");
    rust_files(&dir.path().join("missing"), |_| false);
}

#[test]
#[should_panic(expected = "no Rust source")]
fn a_directory_without_sources_fails() {
    let dir = tempfile::tempdir().expect("a directory");
    std::fs::create_dir_all(dir.path().join("skipped")).expect("a directory");
    std::fs::write(dir.path().join("skipped/a.rs"), "").expect("a file");
    rust_files(dir.path(), |path| path.ends_with("skipped"));
}
