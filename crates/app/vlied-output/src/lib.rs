// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! CLI diagnostic formatters (text, compact, json, sarif, agent,
//! github, gitlab), streams, init, and doctor.
//!
//! Diagnostic output formatters, agent context rendering, thread-local stream
//! redirection, `vlie doctor`, `vlie init`, `vlie list-groups`, and shared CLI
//! reporting helpers for `vlied`.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Agent rendering indexes shared source text and recovery ranges once per source buffer. | a pure data structure or algorithm | REQ-3218, REQ-3230 | `tests/crates/vlied-tests/tests/it/output_agent_index.rs::agent_indexes_shared_source_and_recovery_once` |
//! | Agent NDJSON combines related locations, enclosing scope, and partial AST recovery context cleanly. | a pure data structure or algorithm | REQ-3230 | `tests/crates/vlied-tests/tests/it/output_rendering_contract.rs::agent_covers_kotlin_script_module_info_scopes_code_actions_and_empty_source` |
//! | Diagnostic formats emit stable schemas, fingerprints, related locations and text provenance. | a pure data structure or algorithm | REQ-3216 | `tests/crates/vlied-tests/tests/it/output_rendering_contract.rs::sarif_document_sorts_rules_maps_all_severities_and_records_text_sources` |
//! | Severity counting and floor filtering drop `-Werror` summaries below Warning and preserve errors. | a pure data structure or algorithm | REQ-3211 | `tests/crates/vlied-tests/tests/it/output_severity_contract.rs::drop_below_enforces_floor_and_werror_summary_rule` |
//! | Listing lint groups supports text, compact and json and rejects unsupported formats or bad paths. | configuration, project-model or command-line parsing | REQ-6227 | `tests/crates/vlied-tests/tests/it/output_list_groups_contract.rs::list_groups_supports_text_compact_and_json_via_redirected_stdout` |
//! | Result limits preserve deterministic report order and report exact omitted counts. | property over generated input | REQ-0727 | `tests/crates/vlied-tests/tests/it/output_limit_property.rs::cut_property_keeps_exact_top_k_in_original_relative_order` |
//! | Path translation rewrites text, JSON and URIs once without double-translating overlapping prefixes. | a pure data structure or algorithm | REQ-6222 | `tests/crates/vlied-tests/tests/it/output_rendering_contract.rs::path_translation_handles_json_values_skipped_keys_and_delimiters` |
//! | Doctor reports format workspace readiness in text and JSON and propagate write errors cleanly. | an error path that no source file can reach | REQ-1985 | `tests/crates/vlied-tests/tests/it/output_doctor_project_contract.rs::doctor_run_and_write_report_render_text_and_json_and_handle_errors` |
//! | Thread-local stdout redirection isolates command output and maps broken pipes to exit code 2. | an error path that no source file can reach | REQ-3227 | `tests/crates/vlied-tests/tests/it/output_streams.rs::nested_stdout_scopes_restore_the_original_writer` |

pub mod agent;
mod diagnostics_types;
pub mod doctor;
pub mod init;
pub mod list_groups;
pub mod output;
pub mod project_cli;
pub mod streams;

pub use diagnostics_types::{
    FileDiagnostic, RelatedLocation, STDIN_NAME, relativize, stale_model_diagnostic,
};
pub use vlie::version;
