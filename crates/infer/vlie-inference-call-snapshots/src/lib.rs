// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Speculative call inference state snapshots, rollback, and clearing recorded call results.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | An entry an attempt adds to any saved table is gone after `restore`. | pure data structure or algorithm | — | `tests/crates/vlie-inference-call-snapshots-tests/tests/it/call_snapshot/tables.rs::an_entry_the_attempt_adds_is_gone_after_restore` |
//! | An entry an attempt overwrites in any saved table has its earlier value after `restore`. | pure data structure or algorithm | — | `tests/crates/vlie-inference-call-snapshots-tests/tests/it/call_snapshot/tables.rs::an_entry_the_attempt_overwrites_has_its_earlier_value_after_restore` |
//! | An entry an attempt removes from any saved table is back after `restore`. | pure data structure or algorithm | — | `tests/crates/vlie-inference-call-snapshots-tests/tests/it/call_snapshot/tables.rs::an_entry_the_attempt_removes_is_back_after_restore` |
//! | `restore` leaves every entry outside of the call as the attempt left it. | pure data structure or algorithm | — | `tests/crates/vlie-inference-call-snapshots-tests/tests/it/call_snapshot/tables.rs::restore_neither_drops_nor_reverts_an_entry_outside_the_call` |
//! | An accepted attempt retains its attributed entries and leaves outside entries alone. | pure data structure or algorithm | — | `tests/crates/vlie-inference-call-snapshots-tests/tests/it/call_snapshot/tables.rs::an_accepted_attempt_retains_its_entries_and_leaves_other_entries_alone` |
//! | `restore` undoes any sequence of changes to the call. | property over generated input | — | `tests/crates/vlie-inference-call-snapshots-tests/tests/it/call_snapshot/generated.rs::restore_undoes_any_sequence_of_changes_to_the_call` |
//! | An attempt inside another one is undone on its own. | property over generated input | — | `tests/crates/vlie-inference-call-snapshots-tests/tests/it/call_snapshot/generated.rs::an_attempt_inside_another_is_undone_on_its_own` |
//! | The expressions an attempt saves and restores are those of its own call, however long the body is. | pure data structure or algorithm | — | `tests/crates/vlie-inference-call-snapshots-tests/tests/it/call_snapshot/scope.rs::an_attempt_works_on_its_own_call_however_long_the_body_is` |
//! | A call takes in the bodies of its callbacks. | pure data structure or algorithm | — | `tests/crates/vlie-inference-call-snapshots-tests/tests/it/call_snapshot/scope.rs::a_call_takes_in_the_bodies_of_its_callbacks` |
//! | A safe call belongs to the attempt of its selector. | pure data structure or algorithm | — | `tests/crates/vlie-inference-call-snapshots-tests/tests/it/call_snapshot/scope.rs::a_safe_call_belongs_to_the_attempt_of_its_selector` |
//! | A fact of the flow that an attempt establishes is gone after `restore`. | pure data structure or algorithm | — | `tests/crates/vlie-inference-call-snapshots-tests/tests/it/call_snapshot/flow.rs::a_fact_the_attempt_establishes_is_gone` |
//! | A fact of the flow that an attempt invalidates holds again after `restore`. | pure data structure or algorithm | — | `tests/crates/vlie-inference-call-snapshots-tests/tests/it/call_snapshot/flow.rs::a_fact_the_attempt_invalidates_holds_again` |
//! | An accepted attempt retains its flow facts. | pure data structure or algorithm | — | `tests/crates/vlie-inference-call-snapshots-tests/tests/it/call_snapshot/flow.rs::an_accepted_attempt_keeps_its_flow_facts` |
//! | `restore` drops the lambdas an attempt queues and keeps those queued before. | pure data structure or algorithm | — | `tests/crates/vlie-inference-call-snapshots-tests/tests/it/call_snapshot/flow.rs::the_attempt_leaves_no_lambda_in_the_queue_and_keeps_those_queued_before` |
//! | Each call outside of the attempt that has a postponed argument check is restored with it. | pure data structure or algorithm | — | `tests/crates/vlie-inference-call-snapshots-tests/tests/it/call_snapshot/reported.rs::every_call_with_a_postponed_argument_check_is_restored` |
//! | An accepted attempt preserves whether the call was reported before the trial. | pure data structure or algorithm | — | `tests/crates/vlie-inference-call-snapshots-tests/tests/it/call_snapshot/reported.rs::an_accepted_attempt_retains_the_original_reported_flag` |
//! | Clearing a call drops what its attribution recorded and nothing else. | pure data structure or algorithm | — | `tests/crates/vlie-inference-call-snapshots-tests/tests/it/call_snapshot/clear.rs::clearing_drops_what_the_attribution_of_the_call_recorded_and_nothing_else` |
//! | Rejected speculative attribution restores call, flow and path-resolution facts before the final attribution. | a port contract or isolated crate boundary using `vlie-test-mocks` | — | `tests/crates/vlie-inference-call-completion-tests/src/suspension.rs::rejected_nested_and_contract_trials_restore_each_calls_state` |
//! | Rejected attribution restores the facts the real body walker writes, including nested call and contract effects. | pure data structure or algorithm | — | `tests/crates/vlie-inference-tests/tests/restored/walk_kotlin_call_postponed.rs::rejected_suspend_kotlin_call_restores_all_state_without_trace` |
//! | The snapshot and restoration preserve every preexisting field and discard trial-only writes within its scope. | pure data structure or algorithm | — | `tests/crates/vlie-inference-tests/tests/restored/walk_kotlin_call_postponed.rs::saved_call_state_snapshot_and_restore_preserves_and_reverts_all_fields` |
//! | Snapshot work is bounded by the call subtree. | pure data structure or algorithm | REQ-8530 | `tests/crates/vlie-inference-call-completion-tests/src/suspension.rs::suspension_rollback_work_depends_on_call_subtree_instead_of_surrounding_body` |

/// Snapshots and restores inference state touched by a speculative call.
pub mod call_snapshot;
