// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Pinned real-world project checkout, model preparation, diagnostic
//! baselines, and corpus reporting.

#[cfg(test)]
use vlie_test_support as _;

/// Running and reporting the real-world project corpus checks.
pub mod check_corpus;
/// Git checkout operations shared by source and project corpus preparation.
pub mod checkout;
/// Real-world corpus project metadata shared by checks and benchmarks.
#[path = "check_corpus/projects/mod.rs"]
pub mod projects;
/// Running a child under a peak-resident-set reporter, shared with the benchmarks.
pub mod rusage;
