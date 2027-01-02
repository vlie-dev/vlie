// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Speculative call inference state snapshots, rollback, and clearing recorded call results.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Rejected speculative attribution restores call, flow and path-resolution facts before the final attribution. | a port contract or isolated crate boundary using `vlie-test-mocks` | — | `tests/crates/vlie-inference-call-completion-tests/src/suspension.rs::rejected_nested_and_contract_trials_restore_each_calls_state` |
//! | Rejected attribution restores the facts the real body walker writes, including nested call and contract effects. | pure data structure or algorithm | — | `tests/crates/vlie-inference-tests/tests/restored/walk_kotlin_call_postponed.rs::rejected_suspend_kotlin_call_restores_all_state_without_trace` |
//! | The snapshot and restoration preserve every preexisting field and discard trial-only writes within its scope. | pure data structure or algorithm | — | `tests/crates/vlie-inference-tests/tests/restored/walk_kotlin_call_postponed.rs::saved_call_state_snapshot_and_restore_preserves_and_reverts_all_fields` |
//! | Snapshot work is bounded by the call subtree. | pure data structure or algorithm | REQ-8530 | `tests/crates/vlie-inference-call-completion-tests/src/suspension.rs::suspension_rollback_work_depends_on_call_subtree_instead_of_surrounding_body` |

/// Snapshots and restores inference state touched by a speculative call.
pub mod call_snapshot;
