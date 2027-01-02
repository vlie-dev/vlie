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
//! | Disabled capture replaces the previous record alongside the model | port contract using a shared substitute | REQ-6951 | `tests/crates/vlie-sync-dispatch-tests/tests/it/capture_mode.rs::a_sync_with_capture_off_replaces_the_old_capture_with_a_disabled_record` |
//! | Capture settings do not grant trust | port contract using a shared substitute | REQ-0756 | `tests/crates/vlie-sync-dispatch-tests/tests/it/capture_mode.rs::a_sync_with_capture_off_still_needs_trust` |
//! | The explicit build tool applies only to the outermost build | port contract using a shared substitute | REQ-9762 | `tests/crates/vlie-sync-dispatch-tests/tests/it/nested_builds.rs::a_named_build_system_is_the_outermost_builds_alone` |
//! | Nested build cycles are merged once | port contract using a shared substitute | REQ-9762 | `tests/crates/vlie-sync-dispatch-tests/tests/it/nested_builds.rs::builds_that_include_each_other_are_each_merged_once` |
//! | A failed nested build is recorded once | port contract using a shared substitute | REQ-7067 | `tests/crates/vlie-sync-dispatch-tests/tests/it/nested_builds.rs::a_failed_build_two_builds_include_is_recorded_once` |
//! | Referenced buildSrc and included builds inherit trust | port contract using a shared substitute | REQ-0758 | `tests/crates/vlie-sync-dispatch-tests/tests/it/trust_gate.rs::outer_referenced_buildsrc_and_included_builds_inherit_outer_trust` |
//! | A nested repository requires a separate trust grant | port contract using a shared substitute | REQ-0756 | `tests/crates/vlie-sync-dispatch-tests/tests/it/trust_gate.rs::unreferenced_nested_clone_requires_its_own_trust_grant` |
//! | Automatic sync distinguishes unsynced, legacy, stale, failed and disabled states | port contract using a shared substitute | REQ-0678 | `tests/crates/vlie-sync-dispatch-tests/tests/it/freshness.rs::ensure_model_current_handles_unsynced_legacy_stale_failed_and_no_sync` |
//! | A sync retries once when the build writes its lockfile | port contract using a shared substitute | REQ-1132 | `tests/crates/vlie-sync-dispatch-tests/tests/it/freshness.rs::a_lockfile_the_build_writes_settles_on_the_second_run` |
//! | Sync configuration reaches the actual Gradle process request and tracks init scripts | port contract using a shared substitute | REQ-0678 | `tests/crates/vlie-sync-dispatch-tests/tests/it/freshness/settings.rs::sync_settings_reach_gradle_and_track_init_scripts` |
//! | Sibling worktree reuse rebases paths and module outputs | port contract using a shared substitute | REQ-6223 | `tests/crates/vlie-sync-dispatch-tests/tests/it/template.rs::a_template_stores_checkout_paths_relative_and_rebases_module_outputs` |
//! | A link or a FIFO that replaces a configuration, model, record or build descriptor after its lookup is refused in a confined worker | an error path that no source file can reach | REQ-6222 | `tests/crates/vlie-sync-dispatch-tests/tests/confined_configuration.rs::a_link_or_fifo_that_replaces_a_found_file_is_refused` |
//! | Unknown dispatch rejects extraction for both root and nested models | an error path that no source file can reach | REQ-8721 | `tests/crates/vlie-sync-dispatch-tests/tests/it/sync_dispatch_contracts/mod.rs::dispatch_unit_unknown_backend_rejects_every_extraction_scope` |
//! | Bazel dispatch retains target validation errors | an error path that no source file can reach | REQ-9521 | `tests/crates/vlie-sync-dispatch-tests/tests/it/sync_dispatch_contracts/mod.rs::dispatch_unit_bazel_backend_preserves_target_validation_failure` |
//! | Each explicit backend retains its missing-launcher error | an error path that no source file can reach | REQ-8721 | `tests/crates/vlie-sync-dispatch-tests/tests/it/sync_dispatch_contracts/mod.rs::dispatch_unit_each_backend_preserves_its_missing_launcher_error` |
//! | Explicit tool selection reaches the corresponding trust gate | configuration, project-model or command-line parsing | REQ-0756 | `tests/crates/vlie-sync-dispatch-tests/tests/it/sync_dispatch_contracts/mod.rs::dispatch_unit_fixed_tool_overrides_other_selection_before_trust` |
//! | Cancellation short-circuits each sync entry point | concurrency or cancellation | REQ-0678 | `tests/crates/vlie-sync-dispatch-tests/tests/it/sync_dispatch_contracts/mod.rs::dispatch_unit_cancellation_short_circuits_each_sync_entry` |
//! | Automatic sync modes distinguish disabled and untrusted workspaces | an error path that no source file can reach | REQ-0757 | `tests/crates/vlie-sync-dispatch-tests/tests/it/sync_dispatch_contracts/mod.rs::dispatch_unit_untrusted_first_model_check_distinguishes_all_modes` |
//! | Untrusted Maven packaging avoids invoking a build tool | an error path that no source file can reach | REQ-0756 | `tests/crates/vlie-sync-dispatch-tests/tests/it/sync_dispatch_contracts/mod.rs::dispatch_unit_untrusted_maven_packaging_is_a_no_op` |
//! | Each selected tool reaches its actual backend through the shared process port. | port contract | REQ-8721 | `tests/crates/vlie-sync-dispatch-tests/tests/it/sync_dispatch_contracts/mod.rs::dispatch_unit_successful_routes_use_the_selected_backend_process` |
//! | Packaging an outer Maven module before a nested Gradle build requires the outer build's trust. | port contract | REQ-0756 | `tests/crates/vlie-sync-dispatch-tests/tests/it/sync_dispatch_contracts/nested.rs::packaging_outer_modules_for_a_nested_build_needs_the_outer_roots_trust` |
//! | Maven packaging forwards module selections and warns on recoverable failures, propagating timeout. | port contract | REQ-1130 | `tests/crates/vlie-sync-dispatch-tests/tests/it/sync_dispatch_contracts/mod.rs::dispatch_unit_packaging_propagates_only_sync_ending_errors` |
//! | The Maven route preserves effective reactor reports and ordered classpaths. | configuration, project-model or command-line parsing | REQ-9518 | `tests/sync-models/maven-reactor/` |
//! | The Gradle route preserves a partial model from its report. | configuration, project-model or command-line parsing | REQ-1129 | `tests/sync-models/gradle-basic/` |
//! | The Bazel route preserves partial action query metadata. | configuration, project-model or command-line parsing | REQ-9520 | `tests/sync-models/bazel-basic/` |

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
