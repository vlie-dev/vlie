// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The diagnostics driver integration tests, built as one test binary so a
//! change relinks one executable instead of one per file.

use vlie_test_support as _;

mod analysis_driver;
mod analysis_hir_registry;
mod analysis_semantic_registry;
mod analysis_shared_workers;
mod diagnostic_composition;
mod extensions;
mod java_nullability;
mod jobs_invariance;
mod member_signatures;
mod multifile_const_val;
mod old_kotlin_libraries;
mod source_path_diagnostics;
