// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Context-sensitive reads and capture write tracking.

mod assigned_targets;
mod facts;
mod writes;

pub use assigned_targets::{collect_assigned_targets, collect_loop_assigned_targets};
pub use facts::{is_non_null_bool, is_null_value};
pub use writes::{
    CaptureValueSnapshot, CapturedLocals, LocalRead, completed_capture_relation,
    compute_captured_mutated_locals,
};
