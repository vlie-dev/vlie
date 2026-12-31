// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Project model: convention detection and source root discovery for the Vlie platform.
//!
//! This crate provides Tier 1 (convention-based) project detection:
//! - Filesystem-only scanning (<50ms)
//! - No build file evaluation (no Gradle/Maven parsing)
//! - Standard source root conventions for Java/Kotlin projects
//!
//! The [`detect_project`] function is the main entry point for convention detection.
//!
//! Tier 2 (`vlie sync`) invokes Gradle, Maven, or Bazel to extract the full resolved project model.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Local sync waiters keep arrival order and a cancelled waiter leaves the queue. | concurrency or cancellation | REQ-0678 | `sync::run::tests::local_waiters_keep_arrival_order_and_leave_when_cancelled` |
//! | Task-backed Kotlin libraries are available without executing sibling archives or compiler prerequisites | configuration, project-model or command-line parsing | REQ-9995 | `sync::gradle::kmp_export_tests::kmp_task_backed_libraries_are_available_in_model_run` |
//! | Incompatible Kotlin model getters leave sibling task-backed libraries available and report affected elements | configuration, project-model or command-line parsing | REQ-9995 | `sync::gradle::kotlin_model_tests::kotlin_extension_reports_source_sets_and_generated_roots_without_java` |
//! | Included-build archive ownership and model extraction run with deprecations treated as failures | configuration, project-model or command-line parsing | REQ-9995 | `sync::gradle::invocation_tests::a_renamed_included_build_runs_its_generators_and_model_without_warnings` |
//! | Android Kotlin classpaths use the compiler-selected artifact variant | configuration, project-model or command-line parsing | REQ-9995 | `sync::gradle::kmp_export_tests::android_compilation_uses_selected_class_artifact_view` |
//! | Partial Android compiler views preserve resolved artifacts and coordinates; empty views use the configuration | configuration, project-model or command-line parsing | REQ-9995 | `sync::gradle::kmp_export_tests::android_library_view_preserves_partial_and_empty_classpaths` |
//! | Inherited outgoing test archives supply their source compilation and combined archives stay binary | configuration, project-model or command-line parsing | REQ-9995 | `sync::gradle::output_tests::gradle_custom_test_archive_reaches_consumer_compilation` |
//! | An unplannable classpath producer leaves a partial model with its failure recorded | an error path that no source file can reach | REQ-1129 | `sync::gradle::failure_tests::unplannable_classpath_producer_keeps_model_and_failure` |
//! | An included-build retry replans a named classpath producer and preserves its failure | an error path that no source file can reach | REQ-1129 | `sync::gradle::invocation_tests::verification_retry_uses_the_enclosing_build_for_both_tasks` |
//! | Android Kotlin variant and fallback tests name main as a friend, and KMP tests name associated friends | configuration, project-model or command-line parsing | REQ-2546 | `sync::gradle::output_tests::gradle_sync_records_android_variant_and_fallback_class_output_dirs` |
//! | A failed filtered JAR rewrite preserves the published JAR. | an error path that no source file can reach | REQ-8627 | `sync::maven::unpacked::tests::filtered_ant_unzip_materializes_only_selected_entries_and_respects_clean` |
//! | Gradle generation sidecar replacement preserves complete records. | configuration, project-model or command-line parsing | REQ-8627 | `src/sync/gradle/generation_tests.rs::generation_sidecar_replaces_complete_records_and_removes_empty_outcomes` |
//! | Trust-list updates publish complete records and leave no temporary files. | configuration, project-model or command-line parsing | REQ-8627 | `trust::tests::trust_grant_lookup_list_and_revoke_roundtrip` |
//! | A folder needs a first sync exactly while it holds a Maven, Gradle, or Bazel descriptor and no model | configuration, project-model or command-line parsing | REQ-9953 | `sync::first::tests::a_descriptor_without_a_model_needs_a_first_sync` |
//! | Bazel aspect sync imports Java targets with sources, classpaths, options, generated sources, and annotation processors | configuration, project-model or command-line parsing | REQ-9519 | `sync::bazel::tests::imports_java_targets_with_classpaths_options_generated_sources_and_processors` |
//! | Incremental Bazel sync refreshes affected targets and produces the same model as a full extraction | configuration, project-model or command-line parsing | REQ-9519 | `sync::bazel::tests::incremental_bazel_sync_matches_full_extraction` |
//! | A rejected incremental Bazel extraction preserves the published generated-source tree | configuration, project-model or command-line parsing | REQ-9519 | `src/sync/bazel/incremental_tests.rs::incremental_bazel_failed_fallback_preserves_generated_sources` |
//! | A mixed Bazel target preserves its Kotlin worker inputs and distinct Java compilation | configuration, project-model or command-line parsing | REQ-9520 | `sync::bazel::tests::configured_kotlin_actions_create_mixed_compilations` |
//! | Bazel imports Android and Kotlin compiler actions as JVM compilations | configuration, project-model or command-line parsing | REQ-9522 | `sync::bazel::tests::android_jvm_compiler_actions` |
//! | Checkouts of one project that differ only in their directory have one model fingerprint | configuration, project-model or command-line parsing | REQ-6223 | `cache_identity::tests::the_fingerprint_does_not_depend_on_where_the_checkout_is` |
//! | Release lookup honors the nearest workspace offline setting | configuration, project-model or command-line parsing | REQ-0797 | `config::tests::release_notice_respects_nearest_offline_configuration` |
//! | Relative configuration lookup includes ancestors above the invocation directory | configuration, project-model or command-line parsing | REQ-3300 | `config::tests::relative_configuration_search_reaches_ancestors_of_current_directory` |
//! | Workspace daemon settings are ignored even with invalid values | configuration, project-model or command-line parsing | REQ-3316 | `config::tests::workspace_daemon_settings_are_ignored_even_when_invalid` |
//! | `[lint.rules]` accepts both level strings and parameter tables with optional `level` | configuration, project-model or command-line parsing | REQ-1285 | `config::rules::tests::parses_rule_table_form_with_and_without_level` |
//! | Unknown built-in rule parameters fail with `InvalidRuleParam` | configuration, project-model or command-line parsing | REQ-3302 | `config::rules::tests::rejects_unknown_parameter_on_builtin_rule` |
//! | Mistyped built-in rule parameters fail with `InvalidRuleParam` | configuration, project-model or command-line parsing | REQ-3302 | `config::rules::tests::rejects_wrong_parameter_type_on_builtin_rule` |
//! | Extension-rule parameters pass through unchecked | configuration, project-model or command-line parsing | REQ-3303 | `config::rules::tests::passes_extension_rule_parameters_through_unchecked` |
//! | A dependency tree after the effective POM is left out, and valid markup after its root is not | configuration, project-model or command-line parsing | REQ-9518 | `sync::maven::pom_tests::a_dependency_tree_appended_to_the_effective_pom_is_not_read` |
//! | Maven archive coordinates are relative to the evaluated repository root | configuration, project-model or command-line parsing | REQ-9518 | `sync::maven::toolchain::tests::evaluated_repository_defines_the_coordinate_boundary` |
//! | Installed reactor siblings remain module edges under a custom repository | configuration, project-model or command-line parsing | REQ-9518 | `sync::maven::lifecycle_tests::custom_local_repository_preserves_reactor_edges_and_coordinates` |
//! | A path map declaration splits after a Windows drive letter, plain or verbatim | configuration, project-model or command-line parsing | REQ-6222 | `path_map::tests::a_declaration_splits_after_a_windows_drive` |
//! | A mapped model resolves when the editor opens its workspace by another path than the canonical one | configuration, project-model or command-line parsing | REQ-6222 | `sync::model_file::mapped_tests::maps_a_container_model_opened_by_another_path` |
//! | Every rejected `.vlie.toml` value names its file | configuration, project-model or command-line parsing | REQ-3302 | `config::tests::every_config_error_names_its_file` |
//! | A sync-only load names the file of a rejected value | configuration, project-model or command-line parsing | REQ-3302 | `config::tests::a_sync_only_load_error_names_its_file` |
//! | Invalid sync settings given by the caller name no file | configuration, project-model or command-line parsing | REQ-3302 | `sync::options::tests::invalid_settings_given_by_the_caller_name_no_file` |
//! | A rejected value stays reachable through the error source chain | configuration, project-model or command-line parsing | REQ-3302 | `config::tests::a_rejected_value_keeps_its_source_chain` |
//! | Two Gradle tests seeded from one read-only store keep isolated writable homes and see neither each other's state nor the user's | concurrency or cancellation | — | `sync::gradle::invocation_tests::two_gradle_tests_do_not_see_each_others_state` |
//! | A damaged configuration is read or refused without a panic. | configuration, project-model or command-line parsing | — | `tests/it/readers.rs::a_damaged_configuration_is_read_or_refused` |
//! | A damaged EditorConfig file never stops the lookup. | configuration, project-model or command-line parsing | — | `tests/it/readers.rs::a_damaged_editorconfig_never_stops_the_lookup` |
//! | A damaged project model is read or refused without a panic. | configuration, project-model or command-line parsing | — | `tests/it/readers.rs::a_damaged_project_model_is_read_or_refused` |

#[cfg(test)]
use vlie_test_support as _;

mod cache_identity;
pub mod config;
pub mod convention;
pub mod detector;
pub mod format;
pub mod path_map;
mod repo_group;
pub mod resolve;
pub mod sync;
pub mod trust;
pub mod user_config;
pub mod wrapper;

pub use cache_identity::{
    jdk_identity, load_workspace_model_fingerprint, workspace_model_fingerprint,
};
pub use config::{
    AnalysisSection, BazelSyncSection, BuildPropertyTool, CONFIG_FILE_NAME, CompilerSection,
    Config, ConfigError, ExtensionsSection, GradleSyncSection, InvalidSetting, JavaCompilerConfig,
    KotlinCompilerConfig, LintOverride, LintSection, MavenSyncSection, ProjectSection,
    RefactorSection, RenameSection, RuleSetting, SUPPORTED_SCHEMA_VERSION, StarlarkSection,
    SyncSection, find_config_file, load, load_from, parse,
};
pub use convention::{SourceLanguage, SourceRootEntry, SourceRootKind};
pub use detector::{
    ConventionModel, ConventionModule, JavaVersion, detect_project, enclosing_workspace,
};
pub use format::{
    EditorConfigLookup, EditorConfigProperties, FormatConfigError, FormatConfigs, FormatOverrides,
    FormatSection, FormatSettings, SpecVersion, SpecVersionError, editorconfig_overrides,
    editorconfig_properties, normalize_path,
};
pub use repo_group::{
    GitDirs, RepoGroupId, WorktreeLocation, discover_common_dir, discover_git_dirs,
    discover_repo_group, repo_group_id,
};
pub use resolve::{
    ResolveError, ResolvedClasspath, ResolvedJar, UnresolvedArchive, compute_jar_hash,
    resolve_classpath,
};
pub use sync::{
    BuildInputs, BuildSystemOverride, BuildTool, CaptureMode, ClasspathItem, CompilationConfig,
    CompilationReference, CompilerOutput, DownloadFailure, DownloadFailureKind, EnvironmentError,
    EnvironmentImport, FailedBuild, Freshness, JavaModulePlacement, MODEL_FEATURES,
    ModelSyncOutcome, ModelViolation, ModuleConfig, ModuleCoordinates, ProjectConfig,
    ProjectConfigError, Proxy, SyncCheckMode, SyncEnvironment, SyncError, SyncOptions, SyncStart,
    check_model, collect_build_file_hashes, ensure_model_current, is_build_input,
    load_project_config, model_freshness, needs_first_sync, referenced_build_inputs,
    selected_jdk_in, settings_file, stale_anchors, sync, sync_bazel, sync_gradle, sync_maven,
    tool_proxy, trust_grant_remedy, untrusted_refusal, variable_proxy, write_project_config,
};
pub use trust::{
    TRUST_FILE_NAME, TrustError, TrustPolicy, TrustedWorkspace, is_workspace_trusted,
    is_workspace_trusted_in, list_trusted_workspaces, list_trusted_workspaces_in, revoke_workspace,
    revoke_workspace_in, trust_workspace, trust_workspace_in,
};
pub use wrapper::{BuildSystem, WrapperKind, find_wrapper};
