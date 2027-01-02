// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! .vlie/project.json schema, .vlie.toml configuration loading,
//! workspace trust, and convention detection (SPC-0160).
//!
//! This crate carries no build-tool runners and no XML parser; build sync
//! runtimes live in `vlie-sync-core` and `vlie-sync-{maven,gradle,bazel}`.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Version two compiler settings survive schema upgrade and keep the working set | configuration, project-model or command-line parsing | REQ-1127 | `tests/crates/vlie-project-model-tests/tests/kotlin_schema.rs::v2_release_survives_kotlin_schema_upgrade` |
//! | Unrelated formatting reads proceed and a replaced generation is discarded. | concurrency or cancellation | REQ-3300 | `tests/crates/vlie-project-model-tests/tests/it/project_format_cache_contract.rs::format_publication_rejects_replaced_generation_and_allows_other_readers` |
//! | Malformed or removed formatting configurations invalidate the previous result. | configuration, project-model or command-line parsing | REQ-3300 | `tests/crates/vlie-project-model-tests/tests/it/project_format_cache_contract.rs::format_publication_rechecks_malformed_and_removed_configurations` |
//! | Formatting observations are ordered before unlocked callbacks. | concurrency or cancellation | REQ-3300 | `tests/crates/vlie-project-model-tests/tests/it/project_format_cache_contract.rs::format_publication_orders_observations_before_unlocked_callbacks` |
//! | Equal content reuses the winning section without changing revision. | concurrency or cancellation | REQ-3300 | `tests/crates/vlie-project-model-tests/tests/it/project_format_cache_contract.rs::format_publication_concurrent_equal_content_reuses_winner` |
//! | Recent content is not reparsed. | configuration, project-model or command-line parsing | REQ-3300 | `tests/crates/vlie-project-model-tests/tests/it/project_format_cache_contract.rs::format_publication_reuses_recent_content_without_reparsing` |
//! | Settled stamp hits bypass parsing and replaced stamps invalidate reads. | configuration, project-model or command-line parsing | REQ-3300 | `tests/crates/vlie-project-model-tests/tests/it/project_format_cache_contract.rs::format_publication_settled_stamp_hit_and_replacement` |
//! | EditorConfig ancestor and section order preserves Java and Kotlin overrides. | configuration, project-model or command-line parsing | REQ-8872 | `tests/crates/vlie-project-model-tests/tests/it/model_api/editorconfig.rs::ancestor_and_section_order_preserve_formatter_overrides` |
//! | Trust-list updates publish complete records and leave no temporary files. | configuration, project-model or command-line parsing | REQ-8627 | `tests/crates/vlie-project-model-tests/tests/it/model_api/trust.rs::trust_grant_lookup_list_and_revoke_roundtrip` |
//! | Checkouts of one project that differ only in their directory have one model fingerprint | configuration, project-model or command-line parsing | REQ-6223 | `tests/crates/vlie-project-model-tests/tests/it/model_api/cache_identity.rs::the_fingerprint_does_not_depend_on_where_the_checkout_is` |
//! | Release lookup honors the nearest workspace offline setting | configuration, project-model or command-line parsing | REQ-0797 | `tests/crates/vlie-project-model-tests/tests/it/model_api/config.rs::release_notice_respects_nearest_offline_configuration` |
//! | A directory without a configuration names every place it can inherit one from | configuration, project-model or command-line parsing | REQ-3300 | `tests/crates/vlie-project-model-tests/tests/it/project_config_loading_contract.rs::inherited_configuration_places_end_at_the_directorys_own` |
//! | Relative configuration lookup includes ancestors above the invocation directory | configuration, project-model or command-line parsing | REQ-3300 | `tests/crates/vlie-project-model-tests/tests/it/model_api/config.rs::relative_configuration_search_reaches_ancestors_of_current_directory` |
//! | Workspace daemon settings are ignored even with invalid values | configuration, project-model or command-line parsing | REQ-3316 | `tests/crates/vlie-project-model-tests/tests/it/model_api/config.rs::workspace_daemon_settings_are_ignored_even_when_invalid` |
//! | `[lint.rules]` accepts both level strings and parameter tables with optional `level` | configuration, project-model or command-line parsing | REQ-1285 | `tests/crates/vlie-project-model-tests/tests/it/project_rule_schema.rs::parses_rule_table_form_with_and_without_level` |
//! | Unknown built-in rule parameters fail with `InvalidRuleParam` | configuration, project-model or command-line parsing | REQ-3302 | `tests/crates/vlie-project-model-tests/tests/it/project_rule_schema.rs::rejects_unknown_parameter_on_builtin_rule` |
//! | Mistyped built-in rule parameters fail with `InvalidRuleParam` | configuration, project-model or command-line parsing | REQ-3302 | `tests/crates/vlie-project-model-tests/tests/it/project_rule_schema.rs::rejects_wrong_parameter_type_on_builtin_rule` |
//! | Extension-rule parameters pass through unchecked | configuration, project-model or command-line parsing | REQ-3303 | `tests/crates/vlie-project-model-tests/tests/it/model_api/rules.rs::passes_extension_rule_parameters_through_unchecked` |
//! | A path map declaration splits after a Windows drive letter, plain or verbatim | configuration, project-model or command-line parsing | REQ-6222 | `tests/crates/vlie-project-model-tests/tests/it/project_path_mapping_grammar.rs::a_declaration_splits_after_a_windows_drive` |
//! | A mapped model resolves when the editor opens its workspace by another path than the canonical one | configuration, project-model or command-line parsing | REQ-6222 | `tests/crates/vlie-project-model-tests/tests/it/project_mapped_model.rs::maps_a_container_model_opened_by_another_path` |
//! | Every rejected `.vlie.toml` value names its file | configuration, project-model or command-line parsing | REQ-3302 | `tests/crates/vlie-project-model-tests/tests/it/model_api/config.rs::every_config_error_names_its_file` |
//! | A sync-only load names the file of a rejected value | configuration, project-model or command-line parsing | REQ-3302 | `tests/crates/vlie-project-model-tests/tests/it/model_api/config.rs::a_sync_only_load_error_names_its_file` |
//! | A rejected value stays reachable through the error source chain | configuration, project-model or command-line parsing | REQ-3302 | `tests/crates/vlie-project-model-tests/tests/it/model_api/config.rs::a_rejected_value_keeps_its_source_chain` |
//! | A damaged configuration is read or refused without a panic. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-project-model-tests/tests/it/readers.rs::a_damaged_configuration_is_read_or_refused` |
//! | A damaged EditorConfig file never stops the lookup. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-project-model-tests/tests/it/readers.rs::a_damaged_editorconfig_never_stops_the_lookup` |
//! | A damaged project model is read or refused without a panic. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-project-model-tests/tests/it/readers.rs::a_damaged_project_model_is_read_or_refused` |
//! | Dangling trust-list symlinks and symlinked trust locks are refused | an error path that no source file can reach | REQ-0756 | `tests/crates/vlie-project-model-tests/tests/it/model_api/trust.rs::dangling_symlink_trust_file_and_symlinked_lock_are_rejected` |
//! | A link replacing the checked trust directory cannot supply a trust list. | an error path that no source file can reach | REQ-0758 | `tests/crates/vlie-project-model-tests/tests/it/project_trust_canonicalization.rs::trust_read_refuses_a_directory_link_substituted_after_resolution` |
//! | Directories named like build descriptors are ignored and dotted Java versions parse their major version | configuration, project-model or command-line parsing | REQ-8720 | `tests/crates/vlie-project-model-tests/tests/it/model_api/detector.rs::directory_named_like_descriptor_is_ignored_and_dotted_java_versions_parse_major` |
//! | `.editorconfig` indentation derivation propagates `unset` per EditorConfig 0.17.2 while formatter overrides ignore it | configuration, project-model or command-line parsing | REQ-3314 | `tests/crates/vlie-project-model-tests/tests/it/model_api/editorconfig.rs::derive_indentation_propagates_unset_per_spec_while_overrides_ignore_it` |
//! | `.vlie.toml` strips UTF-8 BOMs and compares user configuration paths canonically | configuration, project-model or command-line parsing | REQ-3300 | `tests/crates/vlie-project-model-tests/tests/it/project_config_loading_contract.rs::parse_strips_utf8_bom_and_compares_user_config_canonically` |
//! | Worktree path relocation orders longer symlink spellings before shorter prefixes | configuration, project-model or command-line parsing | REQ-6223 | `tests/crates/vlie-project-model-tests/tests/it/project_model_relocation.rs::symlink_inside_worktree_produces_same_fingerprint_as_canonical_root` |
//! | Incomplete model flags affect cache identity | configuration, project-model or command-line parsing | REQ-6223 | `tests/crates/vlie-project-model-tests/tests/it/model_api/cache_identity.rs::failed_nested_builds_and_classpath_incomplete_affect_fingerprint` |
//! | Missing generated sources propagate to dependents while classpath-only failures remain local | configuration, project-model or command-line parsing | REQ-8661 | `tests/crates/vlie-project-model-tests/tests/it/model_api/completeness.rs::generated_sources_incomplete_propagates_to_dependents_but_classpath_incomplete_does_not` |
//! | Legacy unresolved reports mark only their affected compilations | configuration, project-model or command-line parsing | REQ-8661 | `tests/crates/vlie-project-model-tests/tests/it/model_api/completeness.rs::legacy_partial_model_without_flags_marks_only_reported_compilations` |
//! | A newer schema wins over incompatible table values | configuration, project-model or command-line parsing | REQ-3300 | `tests/crates/vlie-project-model-tests/tests/it/model_api/config.rs::newer_schema_version_wins_over_a_changed_key_shape` |
//! | Every user configuration key has a corresponding parsed workspace field | configuration, project-model or command-line parsing | REQ-3316 | `tests/crates/vlie-project-model-tests/tests/it/project_config_loading_contract.rs::user_configuration_keys_match_project_schema` |
//! | Compiler options normalize Java and Kotlin flags in order | configuration, project-model or command-line parsing | REQ-3300 | `tests/crates/vlie-project-model-tests/tests/it/model_api/compiler.rs::compiler_options_normalize_in_order` |
//! | Compiler options reject non-analysis flags | an error path that no source file can reach | REQ-3302 | `tests/crates/vlie-project-model-tests/tests/it/model_api/compiler.rs::compiler_options_reject_non_analysis_flags` |
//! | Generated lint settings accept booleans and reject a nonboolean value | an error path that no source file can reach | REQ-3302 | `tests/crates/vlie-project-model-tests/tests/it/model_api/lint.rs::rejects_a_non_boolean_lint_generated_toggle` |
//! | A global severity cannot be off | an error path that no source file can reach | REQ-3302 | `tests/crates/vlie-project-model-tests/tests/it/model_api/lint.rs::rejects_off_as_global_severity` |
//! | Extract-local overrides resolve independent defaults and reject mistyped values | configuration, project-model or command-line parsing | REQ-3300 | `tests/crates/vlie-project-model-tests/tests/it/model_api/config.rs::extract_local_options_apply_each_override_independently` |
//! | Rename overrides resolve their defaults | configuration, project-model or command-line parsing | REQ-3300 | `tests/crates/vlie-project-model-tests/tests/it/model_api/config.rs::rename_options_are_validated_and_defaulted` |
//! | Script budgets enforce both limits | an error path that no source file can reach | REQ-3302 | `tests/crates/vlie-project-model-tests/tests/it/model_api/starlark.rs::a_script_budget_stays_between_one_and_its_maximum` |
//! | Sync-only loading is independent of unrelated settings | configuration, project-model or command-line parsing | REQ-3300 | `tests/crates/vlie-project-model-tests/tests/it/model_api/sync.rs::sync_loads_its_table_without_validating_unrelated_settings` |
//! | Invalid sync values cannot leak credentials in errors | an error path that no source file can reach | REQ-1140 | `tests/crates/vlie-project-model-tests/tests/it/model_api/sync.rs::a_parse_error_names_the_position_and_never_a_property_value` |
//! | Convention detection splits Java and Kotlin roots by language and kind | configuration, project-model or command-line parsing | REQ-8720 | `tests/crates/vlie-project-model-tests/tests/it/model_api/convention.rs::detect_mixed_java_and_kotlin` |
//! | Maven convention detection takes module language levels independently | configuration, project-model or command-line parsing | REQ-8720 | `tests/crates/vlie-project-model-tests/tests/it/model_api/detector.rs::detect_maven_multi_module_version_per_module` |
//! | Download reports select remedies for each failure kind and offline state | configuration, project-model or command-line parsing | REQ-1140 | `tests/crates/vlie-project-model-tests/tests/it/model_api/download.rs::download_remedies_follow_failure_kind_and_offline_state` |
//! | Absent download details fall back to generic host and settings names | configuration, project-model or command-line parsing | REQ-1140 | `tests/crates/vlie-project-model-tests/tests/it/model_api/download.rs::download_remedies_fall_back_to_generic_host_and_settings` |
//! | Language format tables inherit only unset fields from the shared table | configuration, project-model or command-line parsing | REQ-3313 | `tests/crates/vlie-project-model-tests/tests/it/model_api/format.rs::language_tables_inherit_and_override_the_shared_table` |
//! | EditorConfig ignores invalid documents and stops at the source workspace boundary | configuration, project-model or command-line parsing | REQ-8872 | `tests/crates/vlie-project-model-tests/tests/it/model_api/editorconfig.rs::editorconfig_lookup_respects_source_boundary_and_skips_invalid_documents` |
//! | EditorConfig integer-range glob matching supports arbitrarily large integers | configuration, project-model or command-line parsing | REQ-8872 | `tests/crates/vlie-project-model-tests/tests/it/model_api/editorconfig.rs::an_integer_range_has_no_size_limit` |
//! | EditorConfig section and pair names enforce their specified limits | configuration, project-model or command-line parsing | REQ-8872 | `tests/crates/vlie-project-model-tests/tests/it/editorconfig_parser_contract.rs::names_keys_and_values_are_honored_up_to_their_limits` |
//! | An incomplete exported classpath has a user-visible report | configuration, project-model or command-line parsing | REQ-8698 | `tests/crates/vlie-project-model-tests/tests/it/model_api/model.rs::incomplete_report_names_an_incomplete_exported_classpath` |
//! | Incomplete build reports preserve line order and download remedies | configuration, project-model or command-line parsing | REQ-8698 | `tests/crates/vlie-project-model-tests/tests/it/model_api/model.rs::incomplete_report_preserves_failure_lines_and_download_remedies` |
//! | A source filter admits included files except for excluded ones | configuration, project-model or command-line parsing | REQ-9903 | `tests/crates/vlie-project-model-tests/tests/it/model_api/model.rs::a_source_filter_admits_what_its_includes_select_less_its_excludes` |
//! | Version-one model compatibility preserves explicit Java release levels | configuration, project-model or command-line parsing | REQ-1127 | `tests/crates/vlie-project-model-tests/tests/it/model_api/model.rs::a_version_one_release_uses_the_last_parseable_release_argument` |
//! | Rejected models cannot replace published ones | an error path that no source file can reach | REQ-1127 | `tests/crates/vlie-project-model-tests/tests/it/model_api/working_set.rs::writing_a_model_the_loader_rejects_fails_and_writes_nothing` |
//! | Both Java and Kotlin compiler path options are translated through the session | configuration, project-model or command-line parsing | REQ-6222 | `tests/crates/vlie-project-model-tests/tests/it/project_mapped_model.rs::compiler_path_translation_resolves_java_and_kotlin_path_options` |
//! | Mapping selects the longest component prefix and refuses unknown paths | configuration, project-model or command-line parsing | REQ-6222 | `tests/crates/vlie-project-model-tests/tests/it/model_api/path_map.rs::maps_longest_component_prefix_and_refuses_unmapped_paths` |
//! | Nested extraction accepts parent source paths that published models reject | configuration, project-model or command-line parsing | REQ-1127 | `tests/crates/vlie-project-model-tests/tests/it/model_api/refinement.rs::nested_extraction_allows_parent_source_paths_while_root_rejects_them` |
//! | Archive indices must name a real pooled entry | an error path that no source file can reach | REQ-1127 | `tests/crates/vlie-project-model-tests/tests/it/model_api/refinement.rs::every_archive_index_must_name_a_pooled_archive` |
//! | Regular-file reads distinguish missing, special, bounded and invalid UTF-8 data | an error path that no source file can reach | REQ-1132 | `tests/crates/vlie-project-model-tests/tests/it/model_api/regular_file.rs::regular_file_adapter_distinguishes_files_directories_and_missing_paths` |
//! | Invalid Git directories do not mask valid ancestor repositories | configuration, project-model or command-line parsing | REQ-6223 | `tests/crates/vlie-project-model-tests/tests/it/model_api/repo_group.rs::invalid_git_directory_is_skipped` |
//! | Trust comparison normalizes Windows prefixes and component case | configuration, project-model or command-line parsing | REQ-0756 | `tests/crates/vlie-project-model-tests/tests/it/project_trust_path_helpers.rs::windows_verbatim_prefix_stripping_and_case_folding_helpers` |
//! | Directories named like Gradle wrappers are not launchers | configuration, project-model or command-line parsing | REQ-8721 | `tests/crates/vlie-project-model-tests/tests/it/model_api/wrapper.rs::has_gradle_wrapper_false_when_none_or_directory` |
//! | Directories named like Maven wrappers are not launchers | configuration, project-model or command-line parsing | REQ-8721 | `tests/crates/vlie-project-model-tests/tests/it/model_api/wrapper.rs::has_maven_wrapper_false_when_none_or_directory` |
//! | The workspace and in-memory EditorConfig sources agree on bounded UTF-8 reads and missing files. | an error path that no source file can reach | REQ-8872 | `tests/crates/vlie-project-model-tests/tests/it/model_api/editorconfig.rs::editorconfig_source_contract_holds_for_memory_and_workspace_files` |
//! | Authorized descriptor observations enforce regular files and case-sensitive Bazel markers. | port contract using a shared substitute | REQ-8720 | `tests/crates/vlie-project-model-tests/tests/it/model_api/detector.rs::discovery_requires_authorized_regular_descriptors_and_exact_bazel_names` |
//! | Build-system precedence and module order follow the same discovery policy in memory. | port contract using a shared substitute | REQ-8720 | `tests/crates/vlie-project-model-tests/tests/it/model_api/detector.rs::discovery_prefers_gradle_then_maven_and_sorts_only_immediate_modules` |
//! | Version detection falls back after unreadable and oversized build files and stops at the first matching file. | port contract using a shared substitute | REQ-9502 | `tests/crates/vlie-project-model-tests/tests/it/model_api/detector.rs::discovery_version_fallback_skips_unreadable_and_oversized_build_files` |
//! | Workspace and memory discovery agree on lossy build descriptor text and major versions. | port contract using a shared substitute | REQ-8720 | `tests/crates/vlie-project-model-tests/tests/it/model_api/detector.rs::directory_named_like_descriptor_is_ignored_and_dotted_java_versions_parse_major` |
//! | Configuration discovery respects the source boundary, nearest-file precedence and user fallback. | port contract using a shared substitute | REQ-3300 | `tests/crates/vlie-project-model-tests/tests/it/model_api/config.rs::configuration_discovery_uses_scope_and_ordered_workspace_then_user_candidates` |
//! | Sync-only loading is bounded to UTF-8 regular file content and validates only sync values. | port contract using a shared substitute | REQ-3302 | `tests/crates/vlie-project-model-tests/tests/it/model_api/config.rs::configuration_sync_reads_only_bounded_utf8_and_valid_sync_settings` |
//! | Both platform launcher spellings are recognized with regular-file observations. | port contract using a shared substitute | REQ-8721 | `tests/crates/vlie-project-model-tests/tests/it/model_api/wrapper.rs::check_has_gradle_wrapper` |
//! | Repository discovery validates bounded gitfile and commondir reads and canonical common-directory identity. | port contract using a shared substitute | REQ-6223 | `tests/crates/vlie-project-model-tests/tests/it/model_api/repo_group.rs::repository_discovery_handles_gitfile_targets_and_invalid_entries` |
//! | A directory named HEAD cannot identify a repository. | an error path that no source file can reach | REQ-6223 | `tests/crates/vlie-project-model-tests/tests/it/model_api/repo_group.rs::a_directory_named_head_is_not_a_git_repository` |
//! | Trust path identity distinguishes case aliases, nested repositories, missing paths and linked escape attempts. | port contract using a shared substitute | REQ-0756 | `tests/crates/vlie-project-model-tests/tests/it/project_trust_path_helpers.rs::trust_path_observations_reject_unresolved_escape_and_handle_case_aliases` |
//! | Trust updates hold one exclusive lease and preserve existing data on failed writes. | port contract using a shared substitute | REQ-8627 | `tests/crates/vlie-project-model-tests/tests/it/model_api/trust.rs::trust_store_updates_only_exact_roots_under_an_exclusive_lease` |
//! | Session path authorization resolves aliases and refuses shadowed mappings and ungranted libraries. | port contract using a shared substitute | REQ-6222 | `tests/crates/vlie-project-model-tests/tests/it/model_api/path_map.rs::path_map_admission_uses_canonical_identity_and_rejects_shadowing` |
//! | Model fingerprints include configured language and JDK release identities while ignoring volatile sync metadata. | port contract using a shared substitute | REQ-6223 | `tests/crates/vlie-project-model-tests/tests/it/model_api/cache_identity.rs::fingerprint_includes_jdk_content_and_project_versions_but_not_volatile_metadata` |
//! | Configuration selection and release policy distinguish workspace files, user aliases and unreadable content. | port contract using a shared substitute | REQ-0797 | `tests/crates/vlie-project-model-tests/tests/it/model_api/config.rs::config_load_and_release_policy_distinguish_user_workspace_and_read_errors` |
//! | Model publication preserves a working set from an invalid model and leaves prior bytes on failed publication. | port contract using a shared substitute | REQ-9907 | `tests/crates/vlie-project-model-tests/tests/it/model_api/working_set.rs::model_publication_preserves_working_set_and_previous_bytes_on_failure` |
//! | Published models translate session paths before validation and reject ungranted source locations. | port contract using a shared substitute | REQ-6222 | `tests/crates/vlie-project-model-tests/tests/it/model_api/working_set.rs::published_model_loading_applies_session_translation_before_validation` |
//! | Relative configuration starts use source identity and inherited fallback respects scope. | port contract using a shared substitute | REQ-3300 | `tests/crates/vlie-project-model-tests/tests/it/model_api/config.rs::configuration_candidates_use_source_cwd_and_filter_inherited_user_fallback` |
//! | Model file stores agree on atomic writes, rejected publications and removal. | port contract using a shared substitute | REQ-9907 | `tests/crates/vlie-project-model-tests/tests/it/model_api/working_set.rs::model_file_store_contract_holds_for_memory_and_disk` |
//! | Trust stores agree on root identity, exclusive updates and revocation. | port contract using a shared substitute | REQ-8627 | `tests/crates/vlie-project-model-tests/tests/it/model_api/trust.rs::trust_store_contract_holds_for_memory_and_disk` |
//! | Path identity observations agree on regular files, missing paths and links. | port contract using a shared substitute | REQ-6222 | `tests/crates/vlie-project-model-tests/tests/it/model_api/path_map.rs::path_identity_contract_holds_for_memory_and_disk` |
//! | Repository observations agree on worktree layout and nonregular entries. | port contract using a shared substitute | REQ-6223 | `tests/crates/vlie-project-model-tests/tests/it/model_api/repo_group.rs::repository_source_contract_holds_for_memory_and_disk` |
//! | Fingerprint sources agree on configured language and JDK identities. | port contract using a shared substitute | REQ-6223 | `tests/crates/vlie-project-model-tests/tests/it/model_api/cache_identity.rs::fingerprint_source_contract_holds_for_memory_and_disk` |

pub mod cache_identity;
pub mod config;
pub mod convention;
pub mod detector;
pub mod discovery;
pub mod download;
pub mod format;
pub mod model;
pub mod model_file;
pub mod path_map;
pub mod refinement;
pub mod regular_file;
pub mod repo_group;
pub mod trust;
pub mod wrapper;

pub use cache_identity::{
    jdk_identity, load_workspace_model_fingerprint, workspace_model_fingerprint,
};
pub use config::{
    AnalysisSection, BazelSyncSection, BuildPropertyTool, CONFIG_FILE_NAME, CompilerSection,
    Config, ConfigError, ExtensionsSection, GradleSyncSection, InvalidSetting, JavaCompilerConfig,
    KotlinCompilerConfig, LintOverride, LintSection, MavenSyncSection, ProjectSection,
    RefactorSection, RenameSection, RuleSetting, SUPPORTED_SCHEMA_VERSION, StarlarkSection,
    SyncSection, find_config_file, inherited_config_files, load, load_from, parse,
};
pub use convention::{SourceLanguage, SourceRootEntry, SourceRootKind};
pub use detector::{
    ConventionModel, ConventionModule, JavaVersion, detect_project, enclosing_workspace,
};
pub use download::{DownloadFailure, DownloadFailureKind};
pub use format::{
    EditorConfigLookup, EditorConfigProperties, FormatConfigError, FormatConfigs, FormatOverrides,
    FormatSection, FormatSettings, SpecVersion, SpecVersionError, editorconfig_overrides,
    editorconfig_properties, normalize_path,
};
pub use model::{
    ClasspathItem, CompilationConfig, CompilationReference, CompilerConfig, CompilerOutput,
    DependencyConfig, DependencyRef, FailedBuild, JavaModulePlacement, MODEL_FEATURES,
    ModuleConfig, ModuleCoordinates, ModuleDepConfig, PROJECT_CONFIG_VERSION, ProjectConfig,
    SourceFilter, SourceRootConfig, excluded_by,
};
pub use model_file::{ModelError, ModelWriteError, ProjectConfigError, load_project_config};
pub use refinement::{ExtractionScope, ModelViolation};
pub use repo_group::{
    GitDirs, RepoGroupId, WorktreeLocation, discover_common_dir, discover_git_dirs,
    discover_repo_group, repo_group_id,
};
pub use trust::{
    TRUST_FILE_NAME, TrustError, TrustPolicy, TrustedWorkspace, is_workspace_trusted,
    is_workspace_trusted_in, list_trusted_workspaces, list_trusted_workspaces_in, resolved_path,
    revoke_workspace, revoke_workspace_in, trust_workspace, trust_workspace_in,
};
pub use wrapper::BuildSystem;

pub mod completeness;
