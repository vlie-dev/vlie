// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! LSP admission priority, cancellation, snapshot leases, and
//! scheduling policy.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Background work never takes a permit an interactive request needs. | concurrency or cancellation | REQ-1300 | `tests/crates/vlie-lsp-scheduling-tests/tests/it/priority.rs::only_background_methods_wait_for_a_spent_budget` |
//! | A background request gives its permit back when it answers, fails, panics or is cancelled. | concurrency or cancellation | REQ-1299, REQ-1300 | `tests/crates/vlie-lsp-scheduling-tests/tests/it/priority.rs::a_background_request_gives_its_permit_back_however_it_ends` |
//! | A handler that claims the background pool is the only one to take a permit for its request. | concurrency or cancellation | REQ-1300 | `tests/crates/vlie-lsp-scheduling-tests/tests/it/priority.rs::a_handler_that_claims_the_pool_takes_the_only_permit` |
//! | The background pool is exposed only while its request is dispatched, on whichever thread. | concurrency or cancellation | REQ-1300 | `tests/crates/vlie-lsp-scheduling-tests/tests/it/priority_scope.rs::a_claim_on_the_writer_thread_reaches_the_request` |
//! | The background budget leaves half the snapshot guard's limit to interactive requests. | a pure data structure or algorithm | REQ-1300, REQ-8796 | `tests/crates/vlie-lsp-scheduling-tests/tests/it/budget.rs::the_background_budget_leaves_half_the_guard_to_interactive_requests` |
//! | Batches that start together leave two permits to requests. | concurrency or cancellation | REQ-1300 | `tests/crates/vlie-lsp-scheduling-tests/tests/it/budget.rs::batches_that_start_at_once_leave_the_reserve_alone` |
//! | A panic in submitted work ends its run and not its worker. | an error path that no source file can reach | — | `tests/crates/vlie-lsp-scheduling-tests/tests/it/execution.rs::a_panic_in_the_work_ends_the_run_and_not_the_worker` |
//! | A propagated panic is a cancellation only when its revision was cancelled. | concurrency or cancellation | REQ-8309 | `tests/crates/vlie-lsp-scheduling-tests/tests/it/execution.rs::a_propagated_panic_is_classified_by_the_revision` |
//! | The result of a replaced background job is not delivered. | concurrency or cancellation | — | `tests/crates/vlie-lsp-scheduling-tests/tests/it/jobs.rs::a_later_job_of_the_kind_supersedes_the_earlier_one` |
//! | A cancelled run goes on by the change that cancelled it. | concurrency or cancellation | REQ-9817, REQ-9818 | `tests/crates/vlie-lsp-scheduling-tests/tests/it/revisions.rs::a_cancelled_run_goes_on_by_the_change_that_cancelled_it` |
//! | Input handles outlive edits and no storage replacement. | concurrency or cancellation | REQ-9897 | `tests/crates/vlie-lsp-scheduling-tests/tests/it/revisions.rs::handles_outlive_edits_and_read_values_outlive_nothing` |
//! | Edits never exhaust the reruns of a request. | concurrency or cancellation | REQ-9818, REQ-9922 | `tests/crates/vlie-lsp-scheduling-tests/tests/it/retry.rs::edits_never_exhaust_the_reruns` |
//! | A request keeps one permit across its reruns. | concurrency or cancellation | REQ-1300 | `tests/crates/vlie-lsp-scheduling-tests/tests/it/retry.rs::a_request_keeps_its_permit_across_reruns_until_it_ends` |
//! | Each refusal of a shared workspace calls for a retry, a fallback or a report. | an error path that no source file can reach | — | `tests/crates/vlie-lsp-scheduling-tests/tests/it/session_error.rs::each_refusal_calls_for_a_retry_a_fallback_or_a_report` |
//! | A breach drops exactly the snapshots no thread claimed. | concurrency or cancellation | REQ-8796 | `tests/crates/vlie-lsp-scheduling-tests/tests/it/snapshots.rs::a_breach_releases_every_queued_snapshot_of_a_burst` |
//! | Breaches warn once a minute from the third within 60 seconds. | a pure data structure or algorithm | REQ-8796 | `tests/crates/vlie-lsp-scheduling-tests/tests/it/snapshots.rs::three_breaches_within_sixty_seconds_warn_once_a_minute` |
//! | A newer request for a document supersedes the earlier one under every spelling of its URI. | concurrency or cancellation | REQ-1355 | `tests/crates/vlie-lsp-scheduling-tests/tests/it/superseding.rs::a_document_is_known_by_every_spelling_of_its_uri` |
//! | Superseding a request releases the snapshot it still queues. | concurrency or cancellation | REQ-1355 | `tests/crates/vlie-lsp-scheduling-tests/tests/it/superseding.rs::superseding_releases_the_queued_snapshot` |
//! | A list of waiting entries purges abandoned ones in amortized constant work. | a pure data structure or algorithm | REQ-8796 | `tests/crates/vlie-lsp-scheduling-tests/tests/it/waiting.rs::a_burst_looks_at_each_entry_a_constant_number_of_times` |

pub mod execution;
pub mod jobs;
pub mod priority;
pub mod retry;
pub mod revisions;
pub mod session_error;
pub mod snapshots;
pub mod superseding;
pub mod waiting;
