// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The corpus tools' reusable part: running a child under a peak-resident-set
//! reporter, which `check-corpus` and the benchmarks share. The commands
//! themselves live in the `vlie-corpus` binary, the one target that prints.

/// Running a child under a peak-resident-set reporter, shared with the
/// benchmarks.
pub mod rusage;
