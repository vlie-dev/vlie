// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Composite Starlark/WebAssembly extension host wiring, rule file
//! discovery, and script discovery.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Host cancellation takes precedence over an unknown identity, and a known identity is routed to its runtime | concurrency or cancellation | — | `tests/it/wasm_extensions.rs::composite_host_distinguishes_cancellation_and_unknown_extension` |
//! | A second runtime cannot shadow an admitted extension identity | a port contract | — | `tests/it/wasm_extensions.rs::two_runtimes_cannot_shadow_the_same_extension_identity` |
//! | Refused packs are reported with their import | an error path that no source file can reach | — | `tests/it/wasm_extensions.rs::a_refused_pack_is_reported_by_the_workspace_with_its_import` |
//! | An extension cannot observe a same-named pack in another workspace | a port contract | — | `tests/it/wasm_extensions.rs::a_pack_cannot_observe_a_same_named_pack_in_another_workspace` |
//! | Bundled extensions load in the absence of project extensions | a port contract | — | `tests/it/extension_discovery.rs::a_project_without_extensions_loads_the_bundled_ones` |
//! | Untrusted extensions are skipped unread | a port contract | REQ-0792 | `tests/it/extension_discovery.rs::untrusted_extensions_leave_bundled_extensions_active` |
//! | A trusted project can replace a bundled identity | a port contract | — | `tests/it/extension_discovery.rs::an_in_project_extension_replaces_the_bundled_one_of_its_id` |
//! | Invalid manifests and duplicate project identities are refused | an error path that no source file can reach | REQ-1459 | `tests/it/extension_discovery.rs::an_invalid_or_duplicate_extension_is_refused_and_named` |
//! | Evaluation errors refuse the extension and preserve the other plugins | an error path that no source file can reach | REQ-8814 | `tests/it/extension_discovery.rs::an_extension_that_fails_to_evaluate_is_refused_and_named` |
//! | The trust notice gives the appropriate advice and escapes paths | a pure data structure or algorithm | — | `tests/it/extension_discovery.rs::skipped_extension_notice_matches_each_trust_policy` |
//! | Names are ordered and distinguish absent configuration from configuration without imports | a pure data structure or algorithm | REQ-1484 | `tests/it/extension_config_file_inputs.rs::config_names_distinguishes_a_missing_name_from_one_without_imports` |
//! | Watch coverage includes missing imports and deduplicates archive paths | a pure data structure or algorithm | REQ-1497 | `tests/it/extension_config_file_inputs.rs::watched_paths_collapses_archive_entries_and_includes_missing_imports` |
//! | Configuration discovery filters directories and rejects oversized and non-UTF-8 files | an error path that no source file can reach | REQ-1484 | `tests/it/extension_config_file_inputs.rs::configuration_files_are_read_as_untrusted_input` |
//! | Configuration with misleading file length is refused | an error path that no source file can reach | REQ-8810 | `tests/it/extension_config_file_inputs.rs::a_procfs_file_is_not_read_as_configuration` |
//! | Missing imports are normalized and watched until their creation | a port contract | REQ-1497 | `tests/it/extension_config_file_inputs.rs::watch_coverage_missing_import_normalizes_parent_components` |
//! | Imports resolve relative, absolute, environment and archive paths and end cycles | configuration | REQ-1498 | `tests/it/extension_config_file_inputs.rs::import_lines_read_the_files_they_name` |
//! | Config names respect trust and preserve the import keyword | configuration | REQ-1498 | `tests/it/extension_config_file_inputs.rs::config_names_respects_trust_and_preserves_import_keyword` |
//! | Source size limits count bytes and missing files have accurate errors | an error path that no source file can reach | — | `tests/it/extension_config_file_inputs.rs::oversized_multibyte_source_and_missing_config_error_messages_are_accurate` |
//! | Extension directory symlinks are refused | an error path that no source file can reach | — | `tests/it/extension_config_file_inputs.rs::symlinked_extensions_dir_and_subdir_are_refused` |
//! | Configuration inputs have medium durability and active extensions have high durability | incremental recomputation | — | `tests/it/extension_durability.rs::extension_config_files_carries_medium_durability` |
//! | Rule discovery preserves configured directory and path order and loads plain source | configuration | REQ-8894 | `tests/it/rule_discovery.rs::discovers_default_and_configured_rule_dirs_in_order_and_loads_without_manifest` |
//! | Untrusted rules are skipped unread | a port contract | REQ-0792 | `tests/it/rule_discovery.rs::untrusted_workspace_skips_user_rule_files_unread` |
//! | Overlapping rule directories deduplicate in first-seen order | a pure data structure or algorithm | — | `tests/it/rule_discovery.rs::overlapping_rule_dirs_are_deduplicated_in_first_seen_order` |
//! | A missing rule directory is ignored | an error path that no source file can reach | — | `tests/it/rule_discovery.rs::missing_rule_dir_is_ignored` |
//! | Unsafe and non-directory rules paths are refused | an error path that no source file can reach | — | `tests/it/rule_discovery.rs::unsafe_and_non_directory_rule_dirs_are_refused` |
//! | Oversized and undecodable rules are refused | an error path that no source file can reach | — | `tests/it/rule_discovery.rs::oversized_and_non_utf8_rule_files_are_refused` |
//! | Symlinked rules and rule directories are refused | an error path that no source file can reach | — | `tests/it/rule_discovery.rs::symlinks_for_files_subdirectories_and_rule_dirs_are_refused` |
//! | Owned rule text must parse and pass the sandbox | configuration | REQ-1433 | `tests/it/rule_discovery.rs::rule_loading_checks_syntax_and_sandbox_on_owned_source` |
//! | Project scripts are listed only for trusted workspaces | a port contract | REQ-0792 | `tests/it/script_discovery.rs::a_workspace_script_is_listed_only_in_a_trusted_workspace` |
//! | Transform manifests retain their preconditions | configuration | — | `tests/it/script_discovery.rs::transform_discovery_preserves_preconditions` |
//! | One manifest can declare a script and transform | configuration | REQ-0796 | `tests/it/script_discovery.rs::script_and_transform_are_discovered_from_one_extension` |
//! | Listing a script never reads its entry | a port contract | REQ-0792 | `tests/it/script_discovery.rs::a_listing_reads_no_entry_file` |
//! | Sharing a script name refuses ambiguous project scripts | configuration | REQ-0796 | `tests/it/script_discovery.rs::a_name_two_scripts_share_is_refused` |
//! | Broken entry source does not resolve a name collision | configuration | REQ-0796 | `tests/it/script_discovery.rs::duplicate_script_name_with_broken_entry_is_refused_in_both_list_and_collect` |
//! | Rule discovery defaults to the conventional directory | configuration | REQ-8894 | `tests/it/rule_discovery.rs::default_rule_dir_is_discovered_without_config_override` |
//! | Current-directory aliases do not duplicate discovered rules | configuration | — | `tests/it/rule_discovery.rs::curdir_and_plain_rule_dir_entries_deduplicate` |
//! | Failed runtime calls warn and allow other extensions to continue | an error path that no source file can reach | REQ-8814 | `tests/it/wasm_extensions.rs::failed_wasm_calls_report_warnings_and_other_extensions_continue` |
//! | Confined extension source and config readers refuse unauthorized paths and imports. | an error path that no source file can reach | REQ-1484 | `tests/confined_extension_reads.rs::confined_extension_reads_refuse_ungranted_paths_and_imports` |
//! | Archive entry size caps reject oversized and forged uncompressed lengths | an error path that no source file can reach | REQ-1484 | `tests/it/extension_config_file_inputs.rs::archive_import_limits_apply_to_declared_size_and_actual_content` |
//! | Missing environment and home variables refuse imports without creating watch paths | configuration | REQ-1498 | `tests/it/extension_config_file_inputs.rs::home_expansion_and_unset_environment_do_not_create_watch_paths` |
//! | The file cap counts discovered and imported configuration files together | configuration | REQ-1484 | `tests/it/extension_config_file_inputs.rs::configuration_file_limit_includes_transitive_imports_and_discovered_files` |
//! | Trusted project scripts override bundled script identities | configuration | REQ-0796 | `tests/it/script_discovery.rs::trusted_script_overrides_bundled_identity_even_with_a_new_name` |
//! | Reapplying extensions updates the existing configuration input and removes stale imports | incremental recomputation | REQ-1497 | `tests/it/extension_durability.rs::reapplying_collected_extensions_updates_existing_configuration_input` |

mod extension_hosts;
mod extensions;
mod rules;
mod scripts;

pub use extension_hosts::ExtensionHosts;
pub use extensions::{
    CollectedExtensions, ConfigNames, ExtensionConfig, ExtensionReport, ExtensionTrust,
    PROJECT_EXTENSIONS_DIR, RefusedExtension, apply_collected_extensions, apply_extensions,
    collect_extensions, read_extension_config, read_extension_config_with_env, read_source_file,
    skipped_extensions_notice,
};
pub use rules::{
    CollectedRuleFiles, DiscoveredRuleFile, RefusedRuleFile, RuleOrigin, collect_rule_files,
    collect_rule_files_from_config, load_rule_file,
};
pub use scripts::{CollectedScripts, PackagedScript, collect_scripts, list_scripts};
