// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Gradle build-system sync backend and bundled init script.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Task-backed Kotlin libraries are available without executing sibling archives or compiler prerequisites | configuration, project-model or command-line parsing | REQ-9995 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/kmp_exports.rs::kmp_task_backed_libraries_are_available_in_model_run` |
//! | Incompatible Kotlin model getters leave sibling task-backed libraries available and report affected elements | configuration, project-model or command-line parsing | REQ-9995 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/kotlin_model.rs::kotlin_extension_reports_source_sets_and_generated_roots_without_java` |
//! | Included-build archive ownership and model extraction run with deprecations treated as failures | configuration, project-model or command-line parsing | REQ-9995 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/invocation_tests.rs::a_renamed_included_build_runs_its_generators_and_model_without_warnings` |
//! | Android Kotlin classpaths use the compiler-selected artifact variant | configuration, project-model or command-line parsing | REQ-9995 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/kmp_exports.rs::android_compilation_uses_selected_class_artifact_view` |
//! | Partial Android compiler views preserve resolved artifacts and coordinates; empty views use the configuration | configuration, project-model or command-line parsing | REQ-9995 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/kmp_exports.rs::android_library_view_preserves_partial_and_empty_classpaths` |
//! | Inherited outgoing test archives supply their source compilation and combined archives stay binary | configuration, project-model or command-line parsing | REQ-9995 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/output_tests.rs::gradle_custom_test_archive_reaches_consumer_compilation` |
//! | An unplannable classpath producer leaves a partial model with its failure recorded | an error path that no source file can reach | REQ-1129 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/failure_tests.rs::unplannable_classpath_producer_keeps_model_and_failure` |
//! | An included-build retry replans a named classpath producer and preserves its failure | port contract using a shared substitute | REQ-1129 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/invocation_tests.rs::verification_retry_uses_the_enclosing_build_for_both_tasks` |
//! | Android Kotlin variant and fallback tests name main as a friend, and KMP tests name associated friends | configuration, project-model or command-line parsing | REQ-2546 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/output_tests.rs::gradle_sync_records_android_variant_and_fallback_class_output_dirs` |
//! | Gradle generation sidecar replacement preserves complete records. | configuration, project-model or command-line parsing | REQ-8627 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/generation_tests.rs::generation_sidecar_replaces_complete_records_and_removes_empty_outcomes` |
//! | Two Gradle tests seeded from one read-only store keep isolated writable homes and see neither each other's state nor the user's | concurrency or cancellation | — | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/invocation_contract.rs::two_gradle_tests_do_not_see_each_others_state` |
//! | Non-standard compile tasks such as `compileJavaProto` and non-task Gradle failures are not dismissed as user compile errors | an error path that no source file can reach | REQ-8698 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/generation_tests.rs::compile_java_proto_is_not_ignored_and_non_task_failure_fails_only_user_compile_check` |
//! | Generation outcomes deduplicate affected compilations and nonempty reasons. | pure algorithm | REQ-8698 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/generation_tests.rs::generation_outcome_deduplicates_compilations_and_nonempty_reasons` |
//! | Generator dependency records merge in discovery order and ignore incomplete lines. | configuration, project-model or command-line parsing | REQ-8698 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/generation_tests.rs::generator_dependency_records_merge_in_order_and_ignore_incomplete_lines` |
//! | Unknown source-set ownership marks the module incomplete, while global failure marks all compilations. | pure algorithm | REQ-8698 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/generation_tests.rs::generation_outcome_marks_unknown_source_set_conservatively` |
//! | Generation reports preserve one line per affected module in the root build entry. | pure algorithm | REQ-8698 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/generation_tests.rs::apply_generation_outcome_preserves_one_line_per_module_root_report` |
//! | Task classification distinguishes Java and Kotlin compilation from generators. | pure algorithm | REQ-8698 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/generation_tests.rs::is_compile_task_distinguishes_java_and_kotlin_from_generators_and_other_compilers` |
//! | Task failure reports distinguish user errors from processor failures. | configuration, project-model or command-line parsing | REQ-8698 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/generation_tests.rs::collect_failed_generator_tasks_classifies_compile_vs_processor_failures` |
//! | Ignored user compile failures still mark blocked generators incomplete. | pure algorithm | REQ-8698 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/generation_tests.rs::ignored_compile_failure_attributes_blocked_downstream_generators` |
//! | Sync-owned tasks cannot become excluded producer tasks. | configuration, project-model or command-line parsing | REQ-1129 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/invocation_tests.rs::unplannable_sync_tasks_cannot_be_excluded` |
//! | The model invocation selects configuration-cache flags at the release boundary. | pure algorithm | REQ-0996 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/invocation_tests.rs::gradle_model_options_use_configuration_cache_boundary` |
//! | Each model invocation owns its init script and directory lifetime. | concurrency or cancellation | REQ-1130 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/invocation_tests.rs::each_sync_writes_its_own_init_script` |
//! | A model run stops its private daemon. | an error path that no source file can reach | REQ-1130 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/invocation_tests.rs::a_model_run_leaves_no_daemon_behind` |
//! | Init script reports are parsed by their defined prefixes. | configuration, project-model or command-line parsing | REQ-8698 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/invocation_tests.rs::the_init_scripts_lines_are_read_by_their_prefix` |
//! | Verbose invocation hides configured project property values. | an error path that no source file can reach | REQ-1140 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/invocation_tests.rs::verbose_gradle_invocation_omits_project_property_values` |
//! | JVM discovery covers supported host layouts in feature-version order. | configuration, project-model or command-line parsing | REQ-0996 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/jvm_discovery_tests.rs::discover_java_installations_covers_host_layouts_in_version_order` |
//! | JVM discovery rejects launcher stubs and invalid compilers. | an error path that no source file can reach | REQ-0996 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/jvm_discovery_tests.rs::discover_java_installations_rejects_path_stubs_and_invalid_compilers` |
//! | JVM discovery deduplicates version aliases. | configuration, project-model or command-line parsing | REQ-0996 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/jvm_discovery_tests.rs::discover_java_installations_deduplicates_version_alias_symlinks` |
//! | Gradle needs a newer JVM only when its report explicitly requires one. | configuration, project-model or command-line parsing | REQ-0996 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/jvm_retry_tests.rs::required_jvm_major_reads_gradles_message` |
//! | A Gradle failing on an unsupported runtime retries on a compatible JVM. | port contract using a shared substitute | REQ-0996 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/jvm_retry_tests.rs::a_gradle_failing_on_a_jvm_it_does_not_run_on_runs_again_on_one_it_does` |
//! | Toolchain installation paths use the project or system property at the release boundary. | pure algorithm | REQ-0996 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/jvm_retry_tests.rs::toolchain_paths_are_a_system_property_where_gradle_reads_one` |
//! | Interrupted recovery preserves old-schema valid models and reports unreadable output. | an error path that no source file can reach | REQ-1127 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/model_tests.rs::interrupted_sync_preserves_complete_and_unreadable_output` |
//! | BuildSrc merge remaps module IDs, source paths and pooled jar indices. | pure algorithm | REQ-8721 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/model_tests.rs::merge_buildsrc_model_remaps_ids_paths_and_jar_indices` |
//! | Gradle-generated Kotlin DSL accessor roots are dropped without dropping real sources. | pure algorithm | REQ-8721 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/model_tests.rs::merge_buildsrc_model_drops_kotlin_dsl_generated_source_roots_but_keeps_real_ones` |
//! | Javac command-line compilation preserves its class name operands. | configuration, project-model or command-line parsing | REQ-8721 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/model_tests.rs::a_command_line_compile_keeps_its_class_name_operands` |
//! | A model that breaks a refinement rule fails independently of Gradle exit status. | an error path that no source file can reach | REQ-1127 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/failure_tests.rs::a_built_model_breaking_a_rule_fails_the_sync_whatever_the_exit_code` |
//! | A failed model run may retain usable input and record its incomplete status. | an error path that no source file can reach | REQ-8698 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/failure_tests.rs::a_model_from_a_failed_build_is_not_complete` |
//! | A failed run with truncated output reports Gradle failure instead of recovering stale content. | an error path that no source file can reach | REQ-8698 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/failure_tests.rs::a_failed_build_with_truncated_output_reports_gradles_error` |
//! | A failed buildSrc preserves the outer model and its own failure. | an error path that no source file can reach | REQ-8698 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/failure_tests.rs::a_failed_buildsrc_preserves_the_outer_model_and_records_failure` |
//! | Raw model reports redact credentials before fresh or recovered publication. | an error path that no source file can reach | REQ-1140 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/failure_tests.rs::credentials_in_the_scripts_errors_reach_no_model` |
//! | A failed run and unresolved dependencies share one root entry. | an error path that no source file can reach | REQ-8698 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/failure_tests.rs::a_failed_run_and_unresolved_dependencies_share_the_root_entry` |
//! | Gradle release parsing handles qualifiers and rejects malformed components. | configuration, project-model or command-line parsing | REQ-0996 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/retry_tests.rs::installed_gradle_versions_match_wrapper_distribution_versions` |
//! | Only completed wrapper downloads and valid managed Gradle installations supply retries. | configuration, project-model or command-line parsing | REQ-0996 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/retry_tests.rs::discovers_only_completed_wrapper_distributions_and_chooses_newest_gradle_8` |
//! | Gradle 8 retry candidates are ordered by numeric version and path. | pure algorithm | REQ-0996 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/retry_tests.rs::newest_gradle_8_orders_numeric_minor_patch_and_breaks_ties_by_binary` |
//! | Gradle installation discovery deduplicates aliases and rejects unusable candidates. | configuration, project-model or command-line parsing | REQ-0996 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/retry_tests.rs::gradle_discovery_deduplicates_aliases_and_ignores_unusable_installations` |
//! | Wrapper discovery never crosses the trusted workspace boundary. | an error path that no source file can reach | REQ-1139 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/wrapper_tests.rs::a_nested_build_runs_on_the_projects_wrapper` |
//! | Wrapper discovery returns an absolute launch path. | configuration, project-model or command-line parsing | REQ-1139 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/wrapper_tests.rs::find_gradle_returns_absolute_path_for_wrapper` |
//! | Wrapper release determines the supported daemon JVM range. | pure algorithm | REQ-0996 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/wrapper_tests.rs::a_gradle_release_runs_on_the_java_versions_its_compatibility_table_gives` |
//! | Gradle process requests set or explicitly remove JVM and capture environment overrides. | port contract using a shared substitute | REQ-1130 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/invocation_tests.rs::gradle_process_request_sets_and_clears_explicit_environment` |
//! | The private daemon cleanup runs after success or cancellation without replacing the original result. | port contract using a shared substitute | REQ-1130 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/invocation_tests.rs::gradle_daemon_cleanup_is_scoped_and_preserves_the_original_result` |
//! | Model extraction distinguishes malformed and absent output from salvaged valid models. | port contract using a shared substitute | REQ-8698 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/model_tests.rs::gradle_model_process_result_distinguishes_valid_malformed_and_absent_output` |
//! | Global Gradle failures remain incomplete even beside ignored user compile errors. | port contract using a shared substitute | REQ-8698 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/generation_tests.rs::generation_non_task_failures_survive_user_compile_errors` |
//! | Repeated planning failures stay attributed to their named task. | port contract using a shared substitute | REQ-8698 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/generation_tests.rs::generation_repeated_planning_failure_remains_attributed_to_its_task` |
//! | A native codegen retry preserves global failures alongside user errors. | port contract using a shared substitute | REQ-8698 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/generation_tests.rs::generation_native_retry_preserves_global_failures_beside_user_errors` |
//! | Native-codegen fallback reports each generator warning once and retains incomplete marks. | port contract using a shared substitute | REQ-8698 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/generation_integration_tests.rs::the_native_codegen_retry_reports_a_generator_warning_once` |
//! | Wrapper release honors Java properties separators and duplicate-key precedence. | port contract using a shared substitute | REQ-0996 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/invocation_tests.rs::wrapper_release_obeys_java_properties_syntax_and_last_value` |
//! | A completed Gradle distribution ignores an unversioned sibling launcher. | an error path that no source file can reach | REQ-0996 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/retry_tests.rs::gradle_discovery_skips_unversioned_sibling_launcher_in_completed_distribution` |
//! | Gradle installation discovery handles aliases, completion markers, and nonregular entries. | port contract using a shared substitute | REQ-0996 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/retry_tests.rs::gradle_installation_observations_distinguish_aliases_complete_markers_and_nonregular_launchers` |
//! | The JVM minimum-version retry chooses the smallest compatible installed JDK. | port contract using a shared substitute | REQ-8699 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/jvm_retry_tests.rs::a_gradle_needing_a_newer_jvm_retries_on_the_smallest_discovered_jdk` |
//! | Unsupported class major retries immediately on the newest JVM supported by the Gradle release. | port contract using a shared substitute | REQ-0996 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/jvm_retry_tests.rs::a_gradle_with_unsupported_class_major_jumps_to_release_supported_jdk` |
//! | A Gradle 9 wrapper retries the newest installed Gradle 8 solely after a confirmed removed-API plugin failure. | port contract using a shared substitute | REQ-0996 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/retry_tests.rs::gradle_wrapper_retries_installed_gradle_8_only_for_confirmed_gradle_9_plugin_failures` |
//! | A failed included-build verification retry retains its original diagnostic. | port contract using a shared substitute | REQ-9762 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/invocation_tests.rs::failed_included_build_verification_retry_keeps_original_diagnostic` |
//! | Download reports distinguish lenient resolution, process failures, and harmless successful output. | port contract using a shared substitute | REQ-1140 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/model_tests.rs::gradle_download_reports_distinguish_successful_noise_lenient_resolution_and_failed_run` |
//! | Explicit Gradle caches are searched independently of a configured home. | port contract using a shared substitute | REQ-0996 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/retry_tests.rs::explicit_gradle_caches_are_independent_of_the_home_directory` |
//! | Windows JDK search roots come from the supplied sync environment. | port contract using a shared substitute | REQ-0996 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/jvm_discovery_tests.rs::gradle_jdk_search_roots_use_program_files_from_the_sync_environment` |
//! | JDK discovery accepts compiler homes and versioned bundles, rejects invalid release text, and ranks usable homes. | port contract using a shared substitute | REQ-0996 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/jvm_discovery_tests.rs::observed_jdk_installations_require_compiler_launcher_and_valid_release` |
//! | A source-generator failure marks only its owning compilation and keeps siblings complete. | port contract using a shared substitute | REQ-8698 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/generation_failure_tests.rs::failed_source_generator_marks_affected_compilation_classpath_incomplete` |
//! | Native-codegen skip attribution survives the subsequent JCenter model retry. | port contract using a shared substitute | REQ-8698 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/generation_failure_tests.rs::skipped_native_protoc_plugin_preserves_incomplete_mark_across_retries` |
//! | Global generation failure and interrupted recovery preserve persisted attribution through publication. | port contract using a shared substitute | REQ-8698 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/generation_failure_tests.rs::global_generation_failure_and_interrupted_recovery_preserve_incomplete_marks` |
//! | User Java and Kotlin compile failures leave models complete unless a real generator fails. | port contract using a shared substitute | REQ-8698 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/generation_failure_tests.rs::compile_task_failing_on_user_sources_does_not_mark_model_incomplete` |
//! | A native-codegen retry with only user compilation errors keeps its skip flag and incomplete ownership. | port contract using a shared substitute | REQ-8698 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/generation_failure_tests.rs::native_codegen_retry_ignoring_user_compile_error_keeps_skip_flag` |
//! | SDKMAN installation lookup uses the explicit sync environment and supplied path observations. | port contract using a shared substitute | REQ-0996 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/jvm_discovery_tests.rs::discover_java_installations_finds_an_sdkman_jdk` |
//! | Nested verification failures retain the outer model and stop the private Gradle daemon. | port contract using a shared substitute | REQ-9762 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/invocation_tests.rs::nested_verification_failure_preserves_the_outer_model_and_stops_gradle` |
//! | Gradle wrapper release gates the configuration-cache option. | port contract using a shared substitute | REQ-0996 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/invocation_tests.rs::a_gradle_before_6_6_is_not_told_to_skip_the_configuration_cache` |
//! | Installed and linked Gradle launchers gate configuration-cache options for main and buildSrc tasks. | port contract using a shared substitute | REQ-0996 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/invocation_tests.rs::installed_gradle_before_6_6_does_not_skip_configuration_cache_in_buildsrc` |
//! | At the generation exclusion limit, the final unplannable task and root planning failures remain attributed. | port contract using a shared substitute | REQ-8698 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/generation_tests.rs::generation_exclusion_limit_retains_last_failure_and_bounds_retries` |
//! | Malformed generator owner records cannot override warning attribution. | port contract using a shared substitute | REQ-8698 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/generation_tests.rs::generation_warnings_ignore_malformed_owner_records_without_losing_attribution` |
//! | A large producer graph attributes each failed source set while retaining healthy siblings. | pure algorithm | REQ-8698 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/generation_tests.rs::generation_large_task_graph_attributes_many_failed_source_sets` |
//! | Interrupted nested models preserve relative parent source paths and discard malformed or invalid output. | an error path that no source file can reach | REQ-1127 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/model_tests.rs::interrupted_nested_model_recovers_parent_source_paths_but_rejects_invalid_models` |
//! | Malformed and invalid buildSrc output leaves the outer model and its nested failure. | port contract using a shared substitute | REQ-8698 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/model_tests.rs::gradle_buildsrc_rejects_malformed_and_invalid_output_without_losing_outer_model` |
//! | Concurrent invocations own distinct init scripts whose removal leaves other invocations intact. | concurrency or cancellation | REQ-1130 | `tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/invocation_tests.rs::concurrent_gradle_init_scripts_have_independent_lifetimes` |

use std::path::Path;
use vlie_core::ProcessRunner;

pub mod generation;
pub mod invocation;
pub mod jvm;
pub mod model;
mod model_run;
mod report;
pub mod retry;
pub mod wrapper;

use invocation::bundled_gradle_init_script;

use invocation::invoke_gradle;
use jvm::Jvms;
use model::extract_model;
use wrapper::{find_gradle, wrapper_release};

use vlie_sync_core::Extracted;
use vlie_sync_core::options::{SyncError, SyncOptions};
use vlie_sync_core::refinement::ExtractionScope;

/// The model of the Gradle build at `root` alone, which the caller writes:
/// its [`Extracted::raw_output`] is the `sync-output.json` Gradle wrote it
/// to.
///
/// # Errors
///
/// A [`SyncError`] when Gradle gave no model.
pub fn extract_with_process(
    root: &Path,
    options: &SyncOptions,
    scope: ExtractionScope,
    process: &dyn ProcessRunner,
    cleanup_process: &dyn ProcessRunner,
) -> Result<Extracted, SyncError> {
    extract_on_with_process(
        root,
        options,
        &Jvms::of_host(options.sync_environment()),
        scope,
        process,
        cleanup_process,
    )
}

/// Extract with caller-selected JVM candidates and process ports.
///
/// # Errors
/// Returns a sync error when the launcher cannot be found or no usable model
/// can be extracted.
pub fn extract_on_with_process(
    root: &Path,
    options: &SyncOptions,
    jvms: &Jvms,
    scope: ExtractionScope,
    process: &dyn ProcessRunner,
    cleanup_process: &dyn ProcessRunner,
) -> Result<Extracted, SyncError> {
    let gradle = find_gradle(root, options)?;
    let result = extract_with_runners(
        root,
        options,
        jvms,
        &gradle,
        scope,
        process,
        cleanup_process,
    );
    let Err(SyncError::GradleFailed(message)) = &result else {
        return result;
    };
    let wrapper_release = wrapper_release(&gradle);
    let uses_wrapper = gradle.file_stem().is_some_and(|stem| stem == "gradlew");
    if uses_wrapper
        && !(wrapper_release.is_some_and(|release| release.major >= 9)
            && retry::is_gradle_9_plugin_incompatibility(message))
    {
        return result;
    }
    let installed = retry::discover_gradle_installations(options.sync_environment());
    if let Some(selected) = retry::newest_gradle_8(&installed)
        && !retry::same_binary(&gradle, &selected.binary)
    {
        options.report_warn(&format!(
            "Retrying with Gradle {}.{}.{}",
            selected.release.major, selected.release.minor, selected.patch
        ));
        return extract_with_runners(
            root,
            options,
            jvms,
            &selected.binary,
            scope,
            process,
            cleanup_process,
        );
    }
    result
}

/// Extract on a selected launcher using a process port for model and
/// generation tasks, and another for uncancelled daemon cleanup.
///
/// # Errors
/// Returns a sync error when invocation setup fails or the model cannot be
/// extracted or recovered.
pub fn extract_with_runners(
    root: &Path,
    options: &SyncOptions,
    jvms: &Jvms,
    gradle: &Path,
    scope: ExtractionScope,
    runner: &dyn ProcessRunner,
    cleanup_runner: &dyn ProcessRunner,
) -> Result<Extracted, SyncError> {
    let script = bundled_gradle_init_script()?;
    let mut java_home = jvms.default.clone();
    let output_path = vlie_sync_core::raw_files::raw_output_path(root);
    let ctx = model_run::ModelRunContext {
        gradle,
        script: &script,
        root,
        output_path: &output_path,
        jvms,
        options,
        scope,
        runner,
    };
    let result = extract_model(&ctx, &mut java_home);
    // Stop only daemons that this sync created, even if extraction failed.
    if script.registry().is_dir() {
        let _ = invoke_gradle(
            gradle,
            &[script.registry_option(), "--stop".into(), "--quiet".into()],
            root,
            &java_home,
            &options.cleanup_options(),
            cleanup_runner,
        );
    }
    result
}
