// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The corpus tools' reusable parts: the pinned project catalog and a
//! peak-resident-set reporter shared by `check-corpus` and benchmarks.
//! The commands live in the `vlie-corpus` binary, the one target that prints.

/// Running a child under a peak-resident-set reporter, shared with the
/// benchmarks.
pub mod rusage;

/// Real-world corpus project metadata shared by checks and benchmarks.
#[path = "check_corpus/projects/mod.rs"]
pub mod projects;
