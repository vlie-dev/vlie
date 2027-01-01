// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Atomic workspace write transactions, recovery, and dirty-path
//! checks.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | A failed write that reaches rollback restores all files and reports the rollback outcome. | an error path that no source file can reach | REQ-0648 | `tests/crates/vlie-workspace-tests/tests/it/workspace_write_recovery_contract.rs::failure_after_first_rename_rolls_back_all_files` |
//! | A transaction writes its durable manifest with a new file's permissions, never its directory's, which Windows refuses on a file | an error path that no source file can reach | REQ-0648 | `tests/crates/vlie-workspace-tests/tests/it/workspace_write_recovery_contract.rs::the_manifest_has_the_permissions_of_a_new_file` |
//! | Write batches reject non-canonical duplicate paths, refuse overwriting move targets, reject tampered manifests, and spare move conflicts during restore | an error path that no source file can reach | REQ-0648 | `tests/crates/vlie-workspace-tests/tests/it/workspace_write_recovery_contract.rs::restore_spares_move_conflict_even_when_hashes_match_and_normalizes_manifest_paths` |

pub mod write;
