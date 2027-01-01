// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Build-input observations, model freshness generation ordering, and
//! per-folder sync lifecycle for LSP workspaces.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Build-change prompts distinguish raw content, deletion, unreadability and recreation. | a pure data structure or algorithm | REQ-9824 | `tests/crates/vlie-lsp-tests/tests/it/build_state.rs::build_prompt_distinguishes_create_edit_delete_unreadable_and_recreate` |
//! | Repeated build-input churn releases prompt observations and invalidates delayed checks. | concurrency or cancellation | REQ-9824 | `tests/crates/vlie-lsp-tests/tests/it/build_state.rs::build_prompt_churn_retires_membership_and_rejects_late_checks` |
//! | Duplicate or out-of-order build observations produce one prompt, including deletion after retirement. | concurrency or cancellation | REQ-9824 | `tests/crates/vlie-lsp-tests/tests/it/build_state.rs::build_prompt_duplicate_and_retired_deletion_results_are_ordered` |
//! | An untrusted connection's duplicate does not suppress a trusted connection's build-change prompt. | concurrency or cancellation | REQ-9824 | `tests/crates/vlie-lsp-tests/tests/it/build_state.rs::build_prompt_untrusted_duplicate_does_not_supersede_trusted_check` |
//! | Nested VCS repositories cannot prompt by conventional names, but an explicitly opened nested workspace can. | configuration, project-model or command-line parsing | REQ-9824 | `tests/crates/vlie-lsp-tests/tests/it/build_state.rs::build_prompt_nested_repositories_are_never_admitted_by_name` |
//! | Declared external inputs use their owning build for prompts. | configuration, project-model or command-line parsing | REQ-9824 | `tests/crates/vlie-lsp-tests/tests/it/build_state.rs::build_prompt_uses_discovery_for_external_named_inputs` |
//! | Physical aliases share one build-change observation. | a pure data structure or algorithm | REQ-9824 | `tests/crates/vlie-lsp-tests/tests/it/build_state.rs::build_prompt_deduplicates_physical_aliases` |
//! | The last folder sync to end reloads once if any sync succeeded. | concurrency or cancellation | REQ-9824 | `tests/crates/vlie-lsp-tests/tests/it/build_state.rs::the_last_folder_sync_to_end_reloads_once` |
//! | A newer sync supersedes its earlier generation. | concurrency or cancellation | REQ-9824 | `tests/crates/vlie-lsp-tests/tests/it/build_state.rs::a_later_sync_of_a_folder_supersedes_the_earlier` |
//! | Stale model anchors use the same physical path identity as source files. | a pure data structure or algorithm | REQ-1132 | `tests/crates/vlie-lsp-tests/tests/it/build_state.rs::stale_model_anchors_use_physical_paths` |

pub mod observations;
pub mod prompts;
pub mod staleness;
pub mod sync;
