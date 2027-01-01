// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Context-sensitive reads, joins, and capture write tracking.

/// Read flow facts through the current inference context.
pub mod facts;
/// Join facts in the current body view.
pub mod join;
/// Captures and writes.
pub mod writes;

use vlie_hir_queries::NarrowTarget;

pub use facts::{is_non_null_bool, is_null_value};
pub use join::common_facts;
pub use writes::{
    CaptureValueSnapshot, CapturedLocals, LocalRead, collect_assigned_targets,
    collect_assigned_targets_with, collect_loop_assigned_targets,
    collect_loop_assigned_targets_with, completed_capture_relation,
    compute_captured_mutated_locals,
};
