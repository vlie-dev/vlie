// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Fix and refactor command execution, editor buffer checks, transaction preview and workspace writes.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Applying a stale edit is refused and generated sources are excluded. | an error path that no source file can reach | REQ-8755 | `tests/crates/vlied-tests/tests/it/refactor_transaction_contract.rs::apply_refuses_stale_disk_and_admit_rejects_generated_files` |
//! | Check-fix summary lines, dry-run/limit rendering, include/exclude globs, cancellation, and error conversions follow the CLI contract. | configuration, project-model or command-line parsing | REQ-8883 | `tests/crates/vlied-tests/tests/it/fix_edit_commands_contract.rs::check_fix_summary_render_output_compile_globs_and_error_conversions` |
//! | Diagnostic code-action enrichment gates by format and rekeys stdin URIs to `<stdin>` with nonempty edits. | a pure data structure or algorithm | REQ-8881 | `tests/crates/vlied-tests/tests/it/fix_edit_commands_contract.rs::diagnostic_actions_for_format_and_stdin_rekeying` |
//! | Unsaved editor buffer queries preserve caller path spelling, visit each buffer once, and fail closed on daemon faults. | concurrency or cancellation | REQ-0650 | `tests/crates/vlied-tests/tests/it/editor_buffer_query_contract.rs::unsaved_path_selection_preserves_spelling_and_visits_each_buffer_once` |
//! | Fix target parsing, deduplicated offered fixes, view severity precedence, and restore/discard error handling stay consistent. | configuration, project-model or command-line parsing | REQ-0732 | `tests/crates/vlied-tests/tests/it/fix_edit_commands_contract.rs::fix_parse_target_error_display_exit_codes_restore_and_discard` |
//! | Range resolution rejects inverted ranges without panicking, reports ambiguous matches with exit 3, and diffs move-only transactions. | an error path that no source file can reach | REQ-6221, REQ-0729 | `tests/crates/vlied-tests/tests/it/fix_edit_commands_contract.rs::refactor_inverted_range_list_ambiguous_and_transaction_move_only_diff` |
//!
//! ## Review exclusions
//!
//! - Atomic disk persistence and OS file-rename failure injection live in
//!   `vlie-workspace-writes` and are tested at that crate boundary.

pub mod check_fix;
pub mod diagnostic_actions;
pub mod editor_session;
pub mod fix;
pub mod refactor;
pub mod transaction;

use vlied_check::{installed_diagnostics_config, load};
use vlied_output::{output, relativize};
