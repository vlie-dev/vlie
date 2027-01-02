// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! User-guide example extraction and executable project verification.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Verified shell fences preserve commands, output, and requirements | configuration, project-model or command-line parsing | — | `tests/crates/vlie-xtask-guide-tests/tests/guide_api.rs::reads_the_commands_and_marked_output_of_verified_blocks_only` |
//! | Invalid or ambiguous fence markers fail | error path | — | `tests/crates/vlie-xtask-guide-tests/tests/guide_api.rs::rejects_a_block_that_would_silently_not_run_as_written` |
//! | Output matching handles line and inline elisions | pure data structure or algorithm | — | `tests/crates/vlie-xtask-guide-tests/tests/guide_api.rs::matches_marked_output_in_full_with_elisions` |
//! | Only the final command uses the declared exit status | port contract | — | `tests/crates/vlie-xtask-guide-tests/tests/guide_api.rs::only_the_final_command_uses_the_block_exit_status` |
//! | Missing tools skip blocks unless required | port contract | — | `tests/crates/vlie-xtask-guide-tests/tests/guide_api.rs::a_block_whose_program_is_absent_is_skipped_unless_required` |
//! | Each page runs with fresh project and home state | port contract | — | `tests/crates/vlie-xtask-guide-tests/tests/guide_api.rs::builds_each_project_then_runs_every_page_in_order_in_a_fresh_copy_and_home` |
//! | Verified pages preserve existing user settings | port contract | — | `tests/crates/vlie-xtask-guide-tests/tests/guide_api.rs::a_page_that_overwrites_the_users_configuration_fails` |
//! | Published support values agree with source files | port contract | — | `tests/crates/vlie-xtask-guide-tests/tests/guide_api.rs::a_changed_source_fails_the_check` |
//! | Every editor has a guide page and links | port contract | — | `tests/crates/vlie-xtask-guide-tests/tests/guide_api.rs::a_client_without_its_guide_page_fails_the_check` |
//! | Unlisted pages fail support validation | port contract | — | `tests/crates/vlie-xtask-guide-tests/tests/guide_api.rs::an_unlisted_guide_page_fails_the_check` |
//! | Unrecognized release platform suffixes fail validation | error path | — | `tests/crates/vlie-xtask-guide-tests/tests/guide_api.rs::a_platform_with_an_unrecognized_suffix_is_rejected_at_the_source` |
//! | Missing or malformed support sources are reported | error path | — | `tests/crates/vlie-xtask-guide-tests/tests/guide_api.rs::a_missing_or_malformed_support_source_names_the_failure` |
//! | Failed project build prevents page execution | port contract | — | `tests/crates/vlie-xtask-guide-tests/tests/guide_api.rs::a_failed_build_prevents_page_execution` |
//! | Trailing marked blank output does not conceal interior mismatches | pure data structure or algorithm | — | `tests/crates/vlie-xtask-guide-tests/tests/guide_api.rs::trailing_marked_blank_lines_are_ignored_but_interior_lines_are_significant` |
//! | An empty marked command is rejected | error path | — | `tests/crates/vlie-xtask-guide-tests/tests/guide_api.rs::empty_marked_commands_cannot_silently_succeed` |
//! | Page failures report all failing projects and permit subsequent pages | port contract | — | `tests/crates/vlie-xtask-guide-tests/tests/guide_api.rs::a_failed_page_does_not_prevent_later_pages_or_projects` |
//! | Missing required programs fail and unavailable optional pages are omitted | port contract | — | `tests/crates/vlie-xtask-guide-tests/tests/guide_api.rs::optional_unavailable_programs_drop_entire_pages_required_ones_fail` |
//! | Unprepared guide copies never execute | port contract | — | `tests/crates/vlie-xtask-guide-tests/tests/guide_api.rs::source_copy_and_seed_failures_never_run_an_unprepared_page` |
//! | Deleted or unreadable user settings fail verification | error path | — | `tests/crates/vlie-xtask-guide-tests/tests/guide_api.rs::a_deleted_or_unreadable_user_configuration_fails` |
//! | Guide command checks sources before selecting a binary | configuration, project-model or command-line parsing | — | `tests/crates/vlie-xtask-guide-tests/tests/guide_api.rs::guide_command_checks_sources_before_choosing_an_explicit_or_default_binary` |
//! | Invalid platform matrices fail at their source | error path | — | `tests/crates/vlie-xtask-guide-tests/tests/guide_api.rs::invalid_platform_matrices_report_the_source_error` |
//! | Malformed version and missing support data return a source error | error path | — | `tests/crates/vlie-xtask-guide-tests/tests/guide_api.rs::malformed_version_pins_and_missing_support_sections_are_diagnosed` |
//! | The published support page matches the actual repository source tree | isolated crate boundary | — | `tests/crates/vlie-xtask-guide-tests/tests/guide_api.rs::the_support_page_matches_its_sources` |
//! | The real shell adapter captures both streams in order and preserves status | isolated crate boundary | — | `tests/crates/vlie-xtask-guide-tests/tests/guide_api.rs::real_shell_adapter_preserves_combined_output_exit_status_and_spawn_failure` |

pub mod guide;
