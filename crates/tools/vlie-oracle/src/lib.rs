// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! javac and kotlinc conformance oracle (oracle) and recorded fixture
//! verdict runner (verdict).
//!
//! The conformance oracle: runs `vlie check`, `javac` and `kotlinc` on the same
//! files and reports where they disagree (ADR-0395).
//!
//! It drives the `vlie` binary as a user does and links only `vlie-diagnostics`, for
//! the descriptor table, `vlie-sync-dispatch`, for the project file it writes and
//! reads, `vlie-salsa`, for the javac options a build passes, and `vlie-library-index`,
//! for the module each archive is.
//! Run it through `cargo xtask oracle`, which forwards its arguments here
//! (ADR-0408).

pub mod jdk;
pub mod kotlinc;
pub mod oracle;
pub mod verdict;
