// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Speculative call inference state snapshots, rollback, and clearing recorded call results.

/// Snapshots and restores inference state touched by a speculative call.
pub mod call_snapshot;
