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
