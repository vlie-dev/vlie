// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Build-system sync dispatch and project access.
//!
//! Pure configuration, convention detection, `.vlie/project.json` schema, and
//! trust live in [`vlie_project_model`]. Shared sync runtime lives in
//! [`vlie_sync_core`], and the Maven, Gradle, and Bazel sync backends live in
//! `vlie-sync-maven`, `vlie-sync-gradle`, and `vlie-sync-bazel`. This crate
//! combines the three backends behind [`sync()`], [`sync_gradle`],
//! [`sync_maven`], [`sync_bazel`], and [`ensure_model_current`], and
//! re-exports the unified public API.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Unrelated formatting reads proceed and a replaced generation is discarded. | concurrency or cancellation | REQ-3300 | `tests/crates/vlie-project-tests/tests/it/project_format_cache_contract.rs::format_publication_rejects_replaced_generation_and_allows_other_readers` |
//! | Malformed or removed formatting configurations invalidate the previous result. | configuration, project-model or command-line parsing | REQ-3300 | `tests/crates/vlie-project-tests/tests/it/project_format_cache_contract.rs::format_publication_rechecks_malformed_and_removed_configurations` |
//! | Formatting observations are ordered before unlocked callbacks. | concurrency or cancellation | REQ-3300 | `tests/crates/vlie-project-tests/tests/it/project_format_cache_contract.rs::format_publication_orders_observations_before_unlocked_callbacks` |
//! | Equal content reuses the winning section without changing revision. | concurrency or cancellation | REQ-3300 | `tests/crates/vlie-project-tests/tests/it/project_format_cache_contract.rs::format_publication_concurrent_equal_content_reuses_winner` |
//! | Recent content is not reparsed. | configuration, project-model or command-line parsing | REQ-3300 | `tests/crates/vlie-project-tests/tests/it/project_format_cache_contract.rs::format_publication_reuses_recent_content_without_reparsing` |
//! | Settled stamp hits bypass parsing and replaced stamps invalidate reads. | configuration, project-model or command-line parsing | REQ-3300 | `tests/crates/vlie-project-tests/tests/it/project_format_cache_contract.rs::format_publication_settled_stamp_hit_and_replacement` |
//! | EditorConfig ancestor and section order preserves Java and Kotlin overrides. | configuration, project-model or command-line parsing | REQ-8872 | `tests/crates/vlie-project-tests/tests/it/model_api/editorconfig.rs::ancestor_and_section_order_preserve_formatter_overrides` |
//! | A long impact query keeps its temporary expression file until the command exits. | configuration, project-model or command-line parsing | REQ-9519 | `tests/crates/vlie-project-tests/tests/it/bazel_public/contracts/impact_tests.rs::impact_query_retains_long_expression_file_until_command_exits` |
//! | A build input is read only as a regular file, its deleted, changed and unreadable states differ, and an unreadable one makes the model stale | an error path that no source file can reach | REQ-1132 | `tests/crates/vlie-sync-inputs-tests/tests/input_hash.rs::freshness_finds_an_unreadable_build_input_stale` |
//! | A link or a FIFO that replaces a configuration, model, record or build descriptor after its lookup is refused in a confined worker | an error path that no source file can reach | REQ-6222 | `tests/crates/vlie-project-tests/tests/confined_configuration.rs::a_link_or_fifo_that_replaces_a_found_file_is_refused` |
//! | Local sync waiters keep arrival order and a cancelled waiter leaves the queue. | concurrency or cancellation | REQ-0678 | `tests/crates/vlie-project-tests/tests/it/sync_core_api/contracts/run.rs::local_waiters_keep_arrival_order_and_leave_when_cancelled` |
//! | Task-backed Kotlin libraries are available without executing sibling archives or compiler prerequisites | configuration, project-model or command-line parsing | REQ-9995 | `tests/crates/vlie-project-tests/tests/it/gradle_public/kmp_exports.rs::kmp_task_backed_libraries_are_available_in_model_run` |
//! | Incompatible Kotlin model getters leave sibling task-backed libraries available and report affected elements | configuration, project-model or command-line parsing | REQ-9995 | `tests/crates/vlie-project-tests/tests/it/gradle_public/kotlin_model.rs::kotlin_extension_reports_source_sets_and_generated_roots_without_java` |
//! | Included-build archive ownership and model extraction run with deprecations treated as failures | configuration, project-model or command-line parsing | REQ-9995 | `tests/crates/vlie-project-tests/tests/it/gradle_public/contracts/invocation_tests.rs::a_renamed_included_build_runs_its_generators_and_model_without_warnings` |
//! | Android Kotlin classpaths use the compiler-selected artifact variant | configuration, project-model or command-line parsing | REQ-9995 | `tests/crates/vlie-project-tests/tests/it/gradle_public/kmp_exports.rs::android_compilation_uses_selected_class_artifact_view` |
//! | Partial Android compiler views preserve resolved artifacts and coordinates; empty views use the configuration | configuration, project-model or command-line parsing | REQ-9995 | `tests/crates/vlie-project-tests/tests/it/gradle_public/kmp_exports.rs::android_library_view_preserves_partial_and_empty_classpaths` |
//! | Inherited outgoing test archives supply their source compilation and combined archives stay binary | configuration, project-model or command-line parsing | REQ-9995 | `tests/crates/vlie-project-tests/tests/it/gradle_public/output_tests.rs::gradle_custom_test_archive_reaches_consumer_compilation` |
//! | An unplannable classpath producer leaves a partial model with its failure recorded | an error path that no source file can reach | REQ-1129 | `tests/crates/vlie-project-tests/tests/it/gradle_public/failure_tests.rs::unplannable_classpath_producer_keeps_model_and_failure` |
//! | An included-build retry replans a named classpath producer and preserves its failure | an error path that no source file can reach | REQ-1129 | `tests/crates/vlie-project-tests/tests/it/gradle_public/contracts/invocation_tests.rs::verification_retry_uses_the_enclosing_build_for_both_tasks` |
//! | Android Kotlin variant and fallback tests name main as a friend, and KMP tests name associated friends | configuration, project-model or command-line parsing | REQ-2546 | `tests/crates/vlie-project-tests/tests/it/gradle_public/output_tests.rs::gradle_sync_records_android_variant_and_fallback_class_output_dirs` |
//! | A failed filtered JAR rewrite preserves the published JAR. | an error path that no source file can reach | REQ-8627 | `tests/crates/vlie-project-tests/tests/it/maven_public/contracts/unpacked.rs::filtered_ant_unzip_materializes_only_selected_entries_and_respects_clean` |
//! | Gradle generation sidecar replacement preserves complete records. | configuration, project-model or command-line parsing | REQ-8627 | `tests/crates/vlie-project-tests/tests/it/gradle_public/contracts/generation_tests.rs::generation_sidecar_replaces_complete_records_and_removes_empty_outcomes` |
//! | Trust-list updates publish complete records and leave no temporary files. | configuration, project-model or command-line parsing | REQ-8627 | `tests/crates/vlie-project-tests/tests/it/model_api/trust.rs::trust_grant_lookup_list_and_revoke_roundtrip` |
//! | A folder needs a first sync exactly while it holds a Maven, Gradle, or Bazel descriptor and no model | configuration, project-model or command-line parsing | REQ-9953 | `tests/crates/vlie-project-tests/tests/it/sync_core_api/first_sync.rs::a_descriptor_without_a_model_needs_a_first_sync` |
//! | Bazel aspect sync imports Java targets with sources, classpaths, options, generated sources, and annotation processors | configuration, project-model or command-line parsing | REQ-9519 | `tests/crates/vlie-project-tests/tests/it/bazel_public/contracts/mod.rs::imports_java_targets_with_classpaths_options_generated_sources_and_processors` |
//! | Incremental Bazel sync refreshes affected targets and produces the same model as a full extraction | configuration, project-model or command-line parsing | REQ-9519 | `tests/crates/vlie-project-tests/tests/it/bazel_public/contracts/mod.rs::incremental_bazel_sync_matches_full_extraction` |
//! | A rejected incremental Bazel extraction preserves the published generated-source tree | configuration, project-model or command-line parsing | REQ-9519 | `tests/crates/vlie-project-tests/tests/it/bazel_public/contracts/incremental_tests.rs::incremental_bazel_failed_fallback_preserves_generated_sources` |
//! | A mixed Bazel target preserves its Kotlin worker inputs and distinct Java compilation | configuration, project-model or command-line parsing | REQ-9520 | `tests/crates/vlie-project-tests/tests/it/bazel_public/contracts/mod.rs::configured_kotlin_actions_create_mixed_compilations` |
//! | Bazel imports Android and Kotlin compiler actions as JVM compilations | configuration, project-model or command-line parsing | REQ-9522 | `tests/crates/vlie-project-tests/tests/it/bazel_public/contracts/mod.rs::android_jvm_compiler_actions` |
//! | Checkouts of one project that differ only in their directory have one model fingerprint | configuration, project-model or command-line parsing | REQ-6223 | `tests/crates/vlie-project-tests/tests/it/model_api/cache_identity.rs::the_fingerprint_does_not_depend_on_where_the_checkout_is` |
//! | Release lookup honors the nearest workspace offline setting | configuration, project-model or command-line parsing | REQ-0797 | `tests/crates/vlie-project-tests/tests/it/model_api/config.rs::release_notice_respects_nearest_offline_configuration` |
//! | A directory without a configuration names every place it can inherit one from | configuration, project-model or command-line parsing | REQ-3300 | `tests/crates/vlie-project-tests/tests/it/project_config_loading_contract.rs::inherited_configuration_places_end_at_the_directorys_own` |
//! | Relative configuration lookup includes ancestors above the invocation directory | configuration, project-model or command-line parsing | REQ-3300 | `tests/crates/vlie-project-tests/tests/it/model_api/config.rs::relative_configuration_search_reaches_ancestors_of_current_directory` |
//! | Workspace daemon settings are ignored even with invalid values | configuration, project-model or command-line parsing | REQ-3316 | `tests/crates/vlie-project-tests/tests/it/model_api/config.rs::workspace_daemon_settings_are_ignored_even_when_invalid` |
//! | `[lint.rules]` accepts both level strings and parameter tables with optional `level` | configuration, project-model or command-line parsing | REQ-1285 | `tests/crates/vlie-project-tests/tests/it/project_rule_schema.rs::parses_rule_table_form_with_and_without_level` |
//! | Unknown built-in rule parameters fail with `InvalidRuleParam` | configuration, project-model or command-line parsing | REQ-3302 | `tests/crates/vlie-project-tests/tests/it/project_rule_schema.rs::rejects_unknown_parameter_on_builtin_rule` |
//! | Mistyped built-in rule parameters fail with `InvalidRuleParam` | configuration, project-model or command-line parsing | REQ-3302 | `tests/crates/vlie-project-tests/tests/it/project_rule_schema.rs::rejects_wrong_parameter_type_on_builtin_rule` |
//! | Extension-rule parameters pass through unchecked | configuration, project-model or command-line parsing | REQ-3303 | `tests/crates/vlie-project-tests/tests/it/model_api/rules.rs::passes_extension_rule_parameters_through_unchecked` |
//! | A dependency tree after the effective POM is left out, and valid markup after its root is not | configuration, project-model or command-line parsing | REQ-9518 | `tests/crates/vlie-project-tests/tests/it/maven_public/contracts/pom_models.rs::a_dependency_tree_appended_to_the_effective_pom_is_not_read` |
//! | Maven archive coordinates are relative to the evaluated repository root | configuration, project-model or command-line parsing | REQ-9518 | `tests/crates/vlie-project-tests/tests/it/maven_public/contracts/toolchain.rs::evaluated_repository_defines_the_coordinate_boundary` |
//! | Installed reactor siblings remain module edges under a custom repository | configuration, project-model or command-line parsing | REQ-9518 | `tests/crates/vlie-project-tests/tests/it/maven_public/lifecycle_tests.rs::custom_local_repository_preserves_reactor_edges_and_coordinates` |
//! | A path map declaration splits after a Windows drive letter, plain or verbatim | configuration, project-model or command-line parsing | REQ-6222 | `tests/crates/vlie-project-tests/tests/it/project_path_mapping_grammar.rs::a_declaration_splits_after_a_windows_drive` |
//! | A mapped model resolves when the editor opens its workspace by another path than the canonical one | configuration, project-model or command-line parsing | REQ-6222 | `tests/crates/vlie-project-tests/tests/it/project_mapped_model.rs::maps_a_container_model_opened_by_another_path` |
//! | Every rejected `.vlie.toml` value names its file | configuration, project-model or command-line parsing | REQ-3302 | `tests/crates/vlie-project-tests/tests/it/model_api/config.rs::every_config_error_names_its_file` |
//! | A sync-only load names the file of a rejected value | configuration, project-model or command-line parsing | REQ-3302 | `tests/crates/vlie-project-tests/tests/it/model_api/config.rs::a_sync_only_load_error_names_its_file` |
//! | Invalid sync settings given by the caller name no file | configuration, project-model or command-line parsing | REQ-3302 | `tests/crates/vlie-project-tests/tests/it/sync_core_api/options.rs::invalid_settings_given_by_the_caller_name_no_file` |
//! | A rejected value stays reachable through the error source chain | configuration, project-model or command-line parsing | REQ-3302 | `tests/crates/vlie-project-tests/tests/it/model_api/config.rs::a_rejected_value_keeps_its_source_chain` |
//! | Two Gradle tests seeded from one read-only store keep isolated writable homes and see neither each other's state nor the user's | concurrency or cancellation | — | `tests/crates/vlie-project-tests/tests/it/gradle_public/invocation_contract.rs::two_gradle_tests_do_not_see_each_others_state` |
//! | A damaged configuration is read or refused without a panic. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-project-tests/tests/it/readers.rs::a_damaged_configuration_is_read_or_refused` |
//! | A damaged EditorConfig file never stops the lookup. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-project-tests/tests/it/readers.rs::a_damaged_editorconfig_never_stops_the_lookup` |
//! | A damaged project model is read or refused without a panic. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-project-tests/tests/it/readers.rs::a_damaged_project_model_is_read_or_refused` |
//! | Dangling trust-list symlinks and symlinked trust locks are refused | an error path that no source file can reach | REQ-0756 | `tests/crates/vlie-project-tests/tests/it/model_api/trust.rs::dangling_symlink_trust_file_and_symlinked_lock_are_rejected` |
//! | A link replacing the checked trust directory cannot supply a trust list. | an error path that no source file can reach | REQ-0758 | `tests/crates/vlie-project-tests/tests/it/project_trust_canonicalization.rs::trust_read_refuses_a_directory_link_substituted_after_resolution` |
//! | Directories named like build descriptors are ignored and dotted Java versions parse their major version | configuration, project-model or command-line parsing | REQ-8720 | `tests/crates/vlie-project-tests/tests/it/model_api/detector.rs::directory_named_like_descriptor_is_ignored_and_dotted_java_versions_parse_major` |
//! | `.editorconfig` indentation derivation propagates `unset` per EditorConfig 0.17.2 while formatter overrides ignore it | configuration, project-model or command-line parsing | REQ-3314 | `tests/crates/vlie-project-tests/tests/it/model_api/editorconfig.rs::derive_indentation_propagates_unset_per_spec_while_overrides_ignore_it` |
//! | `.vlie.toml` strips UTF-8 BOMs and compares user configuration paths canonically | configuration, project-model or command-line parsing | REQ-3300 | `tests/crates/vlie-project-tests/tests/it/project_config_loading_contract.rs::parse_strips_utf8_bom_and_compares_user_config_canonically` |
//! | Worktree path relocation orders longer symlink spellings before shorter prefixes | configuration, project-model or command-line parsing | REQ-6223 | `tests/crates/vlie-project-tests/tests/it/project_model_relocation.rs::symlink_inside_worktree_produces_same_fingerprint_as_canonical_root` |
//! | Maven `newest_modified` terminates on cyclic directory symlinks while still walking non-cyclic symlinked source directories | an error path that no source file can reach | REQ-9518 | `tests/crates/vlie-project-tests/tests/it/maven_public/contracts/build.rs::newest_modified_does_not_recurse_on_cyclic_directory_symlink` |
//! | Maven `bound_goals` ignores `<phase>none</phase>` and nested `<configuration><goal>` elements | configuration, project-model or command-line parsing | REQ-9760 | `tests/crates/vlie-project-tests/tests/it/maven_public/contracts/compiler.rs::bound_goals_ignores_phase_none_and_configuration_goal_tags` |
//! | Maven toolchain version matching normalizes trailing zeros without prefix-matching patch versions | configuration, project-model or command-line parsing | REQ-9985 | `tests/crates/vlie-project-tests/tests/it/maven_public/contracts/toolchain.rs::version_meets_matches_normalized_minor_and_patch_versions` |
//! | Bazel worker `--flag=value` tokens do not corrupt preceding multi-value flags | configuration, project-model or command-line parsing | REQ-9520 | `tests/crates/vlie-project-tests/tests/it/bazel_public/contracts/actions_tests.rs::worker_equals_flag_does_not_corrupt_preceding_multivalue_flag` |
//! | Credential redaction hides secret assignments, proxy passwords with `/`, and proxy auth headers without corrupting JSON keys or Maven coordinates | an error path that no source file can reach | REQ-1140 | `tests/crates/vlie-project-tests/tests/it/sync_core_api/redact.rs::redacts_key_assignments_json_colons_proxy_at_in_path_and_non_secret_property_urls` |
//! | Maven settings selection honors first-flag precedence, proxy parsing handles `/` in passwords and `@` in paths, and plain Gradle URL properties keep hosts visible | configuration, project-model or command-line parsing | REQ-1140 | `tests/crates/vlie-project-tests/tests/it/sync_core_api/network_settings.rs::maven_settings_uses_first_flag_and_variable_proxy_handles_slash_in_password_and_at_in_path` |
//! | Download classification recognizes Bazel fatal offline/404 errors and multiline Gradle search locations while ignoring warnings | an error path that no source file can reach | REQ-1140 | `tests/crates/vlie-project-tests/tests/it/sync_core_api/download_reports.rs::bazel_404_offline_and_gradle_multiline_search_locations_are_classified` |
//! | Empty `SyncEnvironment` does not leak the daemon host home directory and accepts tab-delimited `export` lines | an error path that no source file can reach | REQ-1140 | `tests/crates/vlie-project-tests/tests/it/sync_core_api/environment_contract.rs::empty_sync_environment_does_not_leak_host_home_and_supports_export_tab` |
//! | Directories named `pom.xml` or `build.gradle` are not selected as build systems | configuration, project-model or command-line parsing | REQ-8721 | `tests/crates/vlie-project-tests/tests/it/sync_core_api/selection.rs::directory_named_pom_or_build_gradle_is_not_selected_as_build_system` |
//! | Non-standard compile tasks such as `compileJavaProto` and non-task Gradle failures are not dismissed as user compile errors | an error path that no source file can reach | REQ-8698 | `tests/crates/vlie-project-tests/tests/it/gradle_public/contracts/generation_tests.rs::compile_java_proto_is_not_ignored_and_non_task_failure_fails_only_user_compile_check` |
//! | Bare `.gradle` and bare `settings` prefixes are not matched as Gradle build inputs | configuration, project-model or command-line parsing | REQ-1132 | `tests/crates/vlie-sync-inputs-tests/tests/contracts/hashes.rs::dot_gradle_and_bare_settings_prefix_are_not_build_inputs` |
//! | Named build inputs normalize parent references, including missing files. | configuration, project-model or command-line parsing | REQ-1132 | `tests/crates/vlie-sync-inputs-tests/tests/hashes.rs::referenced_build_inputs_normalizes_parent_references_for_existing_and_missing_files` |
//! | Named build inputs retain symlink aliases for delta comparisons and notice directory link removal. | configuration, project-model or command-line parsing | REQ-1132 | `tests/crates/vlie-sync-inputs-tests/tests/hashes.rs::referenced_build_inputs_preserve_symlink_aliases_and_watch_removal` |

pub mod sync;

pub use sync::{
    BuildInput, BuildInputs, BuildSystemOverride, BuildTool, CaptureMode, ClasspathItem,
    CompilationConfig, CompilationReference, CompilerOutput, DownloadFailure, DownloadFailureKind,
    EnvironmentError, EnvironmentImport, FailedBuild, Freshness, InputChange, JavaModulePlacement,
    MODEL_FEATURES, ModelSyncOutcome, ModelViolation, ModuleConfig, ModuleCoordinates,
    ProjectConfig, ProjectConfigError, Proxy, StaleInput, SyncCheckMode, SyncEnvironment,
    SyncError, SyncOptions, SyncStart, build_file_for, build_input_path, check_model,
    collect_build_file_hashes, ensure_model_current, folder_holding, hash_build_input,
    is_build_input, load_project_config, model_freshness, needs_first_sync,
    referenced_build_inputs, selected_jdk_in, settings_file, stale_anchors, sync, sync_bazel,
    sync_gradle, sync_maven, tool_proxy, trust_grant_remedy, untrusted_refusal, variable_proxy,
    write_project_config,
};
pub use vlie_project_model::{
    AnalysisSection, BazelSyncSection, BuildPropertyTool, BuildSystem, CONFIG_FILE_NAME,
    CompilerSection, Config, ConfigError, ConventionModel, ConventionModule, EditorConfigLookup,
    EditorConfigProperties, ExtensionsSection, FormatConfigError, FormatConfigs, FormatOverrides,
    FormatSection, FormatSettings, GitDirs, GradleSyncSection, InvalidSetting, JavaCompilerConfig,
    JavaVersion, KotlinCompilerConfig, LintOverride, LintSection, MavenSyncSection, ProjectSection,
    RefactorSection, RenameSection, RepoGroupId, RuleSetting, SUPPORTED_SCHEMA_VERSION,
    SourceLanguage, SourceRootEntry, SourceRootKind, SpecVersion, SpecVersionError,
    StarlarkSection, SyncSection, TRUST_FILE_NAME, TrustError, TrustPolicy, TrustedWorkspace,
    WorktreeLocation, config, convention, detect_project, detector, discover_common_dir,
    discover_git_dirs, discover_repo_group, editorconfig_overrides, editorconfig_properties,
    enclosing_workspace, find_config_file, format, inherited_config_files, is_workspace_trusted,
    is_workspace_trusted_in, jdk_identity, list_trusted_workspaces, list_trusted_workspaces_in,
    load, load_from, load_workspace_model_fingerprint, normalize_path, parse, path_map,
    repo_group_id, revoke_workspace, revoke_workspace_in, trust, trust_workspace,
    trust_workspace_in, workspace_model_fingerprint, wrapper,
};
pub use vlie_sync_core::{
    ResolveError, ResolvedClasspath, ResolvedJar, UnresolvedArchive, compute_jar_hash, resolve,
    resolve_classpath,
};
