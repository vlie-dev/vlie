// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Helpers the `vlie-corpus` integration tests share.

/// The `vlie-corpus` binary under test.
///
/// A nextest archive runs its tests on another machine, where the path
/// Cargo compiled into `CARGO_BIN_EXE_vlie-corpus` doesn't exist, so the
/// path nextest names at run time comes first.
pub fn vlie_corpus_bin() -> String {
    std::env::var("NEXTEST_BIN_EXE_vlie-corpus")
        .or_else(|_| std::env::var("CARGO_BIN_EXE_vlie-corpus"))
        .unwrap_or_else(|_| env!("CARGO_BIN_EXE_vlie-corpus").to_owned())
}

/// Copies the committed `javac` parse-only manifest into the `tests/` directory
/// of the scratch repository at `root`, where `corpus check` loads it from the
/// working directory.
///
/// The source directory comes from the run-time `CARGO_MANIFEST_DIR`, which
/// nextest points at the workspace it extracted a test archive into.
pub fn copy_javac_manifest(root: &std::path::Path) {
    let manifest_dir = std::env::var("CARGO_MANIFEST_DIR")
        .unwrap_or_else(|_| env!("CARGO_MANIFEST_DIR").to_owned());
    let committed =
        std::path::Path::new(&manifest_dir).join("../../tests/corpus-javac-manifest.json");
    std::fs::create_dir_all(root.join("tests")).expect("create tests dir");
    std::fs::copy(committed, root.join("tests/corpus-javac-manifest.json"))
        .expect("copy the committed javac manifest");
}
