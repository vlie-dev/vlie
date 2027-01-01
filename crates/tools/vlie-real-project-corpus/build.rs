// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Fingerprints the code that writes a corpus project's model.
//!
//! `check-corpus --prepare` keeps a project's `.vlie/project.json` only while
//! the sync that wrote it is the one built now, so a change to the sync
//! re-syncs every project without anyone bumping a constant. The fingerprint
//! is an XXH3-128 hash over each source's workspace-relative path and bytes,
//! in sorted path order, because `DefaultHasher` may change between Rust
//! releases.

use std::path::{Path, PathBuf};

/// The files and directories whose code shapes the model `vlie_sync_dispatch::sync`
/// writes, relative to the workspace root: the sync itself, the `core and project-model`
/// code it calls to parse javac options, read versions, find JDKs, name
/// Kotlin platforms, join paths and hash captured files, and the javac plugin
/// source it embeds.
const SYNC_SOURCES: &[&str] = &[
    "crates/workspace/vlie-project-model/Cargo.toml",
    "crates/workspace/vlie-project-model/src",
    "crates/workspace/vlie-sync-core/Cargo.toml",
    "crates/workspace/vlie-sync-core/src",
    "crates/workspace/vlie-sync-inputs/Cargo.toml",
    "crates/workspace/vlie-sync-inputs/src",
    "crates/workspace/vlie-sync-maven/Cargo.toml",
    "crates/workspace/vlie-sync-maven/src",
    "crates/workspace/vlie-sync-gradle/Cargo.toml",
    "crates/workspace/vlie-sync-gradle/src",
    "crates/workspace/vlie-sync-bazel/Cargo.toml",
    "crates/workspace/vlie-sync-bazel/src",
    "crates/workspace/vlie-sync-dispatch/Cargo.toml",
    "crates/workspace/vlie-sync-dispatch/src",
    "crates/base/vlie-core/src/javac_args.rs",
    "crates/base/vlie-runtime/src/jdk.rs",
    "crates/base/vlie-core/src/kmp.rs",
    "crates/base/vlie-core/src/path.rs",
    "crates/base/vlie-core/src/version.rs",
    "crates/base/vlie-core/src/file_id",
    "tools/vlie-capture",
];

fn main() {
    let manifest_dir = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("set by cargo"));
    let workspace = manifest_dir
        .parent()
        .and_then(Path::parent)
        .and_then(Path::parent)
        .expect("vlie-real-project-corpus lives at crates/tools/vlie-real-project-corpus");

    let mut files = Vec::new();
    for source in SYNC_SOURCES {
        let path = workspace.join(source);
        // A directory's own entry makes cargo rerun when a file is added or
        // removed under it, which no per-file entry can catch.
        println!("cargo:rerun-if-changed={}", path.display());
        collect_files(&path, &mut files);
    }
    files.sort();

    let mut hasher = xxhash_rust::xxh3::Xxh3::new();
    for file in &files {
        let relative = file
            .strip_prefix(workspace)
            .expect("collected under the workspace");
        let bytes =
            std::fs::read(file).unwrap_or_else(|e| panic!("reading {}: {e}", file.display()));
        hasher.update(relative.to_string_lossy().replace('\\', "/").as_bytes());
        hasher.update(&[0]);
        hasher.update(&(bytes.len() as u64).to_le_bytes());
        hasher.update(&bytes);
    }
    println!(
        "cargo:rustc-env=VLIE_CORPUS_SYNC_FINGERPRINT={:032x}",
        hasher.digest128()
    );
}

/// Adds `path` if it is a file, or every file under it if it is a directory.
fn collect_files(path: &Path, files: &mut Vec<PathBuf>) {
    if path.is_dir() {
        let entries =
            std::fs::read_dir(path).unwrap_or_else(|e| panic!("listing {}: {e}", path.display()));
        for entry in entries {
            let entry = entry.unwrap_or_else(|e| panic!("listing {}: {e}", path.display()));
            // A hidden file, such as a `.DS_Store`, is no source, and hashing
            // it would make one machine re-sync for nothing.
            if entry.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            collect_files(&entry.path(), files);
        }
    } else if path.is_file() {
        files.push(path.to_path_buf());
    } else {
        panic!("{} is a sync source but doesn't exist", path.display());
    }
}
