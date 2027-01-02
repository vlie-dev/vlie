// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Maven build-system sync backend, effective POM parser, and reactor
//! resolution.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Ant filters union unpacked compile entries and remove cleaned test entries. | pure algorithm | REQ-9518 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/ant.rs::maven_unit_unpacked_filters_union_compile_and_subtract_test_cleanup` |
//! | Unpacked archive coordinates interpolate the declared dependency version. | configuration, project-model or command-line parsing | REQ-9518 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/ant.rs::unpacked_archives_take_the_version_the_build_resolves` |
//! | The processor detector recognizes javac options and their operands, with the last processing mode winning. | configuration, project-model or command-line parsing | REQ-9512 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/lifecycle.rs::maven_unit_processor_detection_uses_javac_option_grammar` |
//! | A reactor sibling can declare an annotation processor before the JAR is built. | configuration, project-model or command-line parsing | REQ-9516 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/lifecycle.rs::custom_repository_sibling_processor_is_detected_from_sources` |
//! | Freshness checks terminate at cyclic symlinks and still visit other linked directories. | an error path that no source file can reach | REQ-9518 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/build.rs::newest_modified_does_not_recurse_on_cyclic_directory_symlink` |
//! | A default compiler execution supplies its own javac settings and processor arguments. | configuration, project-model or command-line parsing | REQ-9512 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/compilations.rs::maven_compiler_proc_property_and_execution_processor_paths_with_classifier` |
//! | Only active build-helper source goals contribute roots to their corresponding compilation. | configuration, project-model or command-line parsing | REQ-1134 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/compiler.rs::maven_unit_build_helper_ignores_disabled_and_non_source_executions` |
//! | A disabled execution and a nested configuration goal do not bind compilation. | configuration, project-model or command-line parsing | REQ-9760 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/compiler.rs::bound_goals_ignores_phase_none_and_configuration_goal_tags` |
//! | Reactor-only recovery preserves scope and requires no Maven resolution. | pure algorithm | REQ-9518 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/effective.rs::maven_unit_reactor_only_recovery_needs_no_repository_or_process` |
//! | Snapshot version recognition requires the full timestamp and build number. | pure algorithm | REQ-9518 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/effective.rs::snapshot_versions_require_a_timestamp_and_build_number` |
//! | Only active extra source compilations take roots and carry their own inclusion filters. | configuration, project-model or command-line parsing | REQ-9760 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/extras.rs::maven_unit_only_active_extra_executions_take_source_roots` |
//! | Generator roots remain reserved when their execution is disabled. | configuration, project-model or command-line parsing | REQ-1134 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/generated.rs::maven_unit_disabled_generator_reserves_roots_without_requiring_them` |
//! | Fallback discovery respects nested declared generated roots. | configuration, project-model or command-line parsing | REQ-1134 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/generated.rs::fallback_respects_nested_declared_generated_roots` |
//! | The extraction lifecycle publishes usable model data with the error from a failed model run. | an error path that no source file can reach | REQ-1129 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/failure.rs::a_failed_model_run_keeps_its_error_in_the_saved_model` |
//! | The model run generates main and test sources without compiling. | configuration, project-model or command-line parsing | REQ-9511 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/lifecycle_tests.rs::model_run_uses_process_test_sources_without_maven_test_skip` |
//! | The effective POM document must describe a project or reactor. | configuration, project-model or command-line parsing | REQ-9518 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/pom.rs::maven_unit_effective_document_requires_a_project_root` |
//! | The effective POM remains readable when a dependency tree follows its document. | configuration, project-model or command-line parsing | REQ-9518 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/pom_models.rs::a_dependency_tree_appended_to_the_effective_pom_is_not_read` |
//! | The last javac output path wins without interpreting option operands as options. | configuration, project-model or command-line parsing | REQ-9518 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/pom_models.rs::maven_unit_explicit_javac_output_handles_missing_values_and_last_output` |
//! | Sibling JAR coordinates identify a reactor module and its test compilation. | configuration, project-model or command-line parsing | REQ-9518 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/pom.rs::a_sibling_on_the_classpath_is_a_module_edge` |
//! | Reactor discovery reads nonblank direct module entries in project and profile order. | configuration, project-model or command-line parsing | REQ-1138 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/reactor.rs::maven_unit_module_listing_reads_only_nonblank_direct_entries` |
//! | Reactor discovery follows nested aggregators and explicit POM-file entries without cycles or escaping the root. | configuration, project-model or command-line parsing | REQ-1138 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/reactor.rs::reactor_poms_follows_nested_aggregators_and_pom_file_entries` |
//! | Reactor-built generator plugins match consumers by group and artifact together. | pure algorithm | REQ-9518 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/recovery.rs::maven_unit_generator_plugin_matching_requires_full_coordinates` |
//! | Best-effort runs propagate errors ending the entire sync. | an error path that no source file can reach | REQ-1130 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/lifecycle.rs::maven_unit_best_effort_only_propagates_sync_ending_errors` |
//! | Maven progress describes goals and phases while leaving out project selectors. | pure algorithm | REQ-9515 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/lifecycle.rs::maven_unit_run_description_omits_file_and_project_selectors` |
//! | The first complete matching JDK entry supplies the toolchain. | configuration, project-model or command-line parsing | REQ-9985 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/toolchain.rs::maven_unit_toolchain_selection_skips_incomplete_and_other_toolchains` |
//! | Repository caching preserves whether Maven confirmed the local path. | configuration, project-model or command-line parsing | REQ-9518 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/toolchain.rs::maven_unit_repository_cache_keeps_evaluation_provenance` |
//! | Maven archive coordinates are relative to the evaluated repository boundary. | configuration, project-model or command-line parsing | REQ-9518 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/toolchain.rs::evaluated_repository_defines_the_coordinate_boundary` |
//! | Toolchain version matching ignores trailing zero components. | pure algorithm | REQ-9985 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/toolchain.rs::version_meets_matches_normalized_minor_and_patch_versions` |
//! | Repository URLs merge policy flags and preserve XML text. | configuration, project-model or command-line parsing | REQ-9518 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/tree.rs::maven_unit_repository_policy_merges_same_urls_and_escapes_text` |
//! | Resolver errors belong only to the synthetic reactor child identified by Maven. | an error path that no source file can reach | REQ-9759 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/tree.rs::maven_unit_diagnostics_do_not_poison_other_recovery_children` |
//! | Empty unpack requests do not evaluate the Maven repository. | pure algorithm | REQ-9518 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/unpacked.rs::maven_unit_no_unpack_items_leaves_repository_unresolved` |
//! | Failed filtered JAR publication leaves the existing JAR intact. | an error path that no source file can reach | REQ-8627 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/unpacked.rs::filtered_ant_unzip_materializes_only_selected_entries_and_respects_clean` |
//! | Maven artifact ranges preserve endpoint inclusivity and disjoint intervals. | pure algorithm | REQ-9518 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/version.rs::maven_unit_version_ranges_handle_union_and_endpoint_boundaries` |
//! | Installed reactor siblings remain module edges under a custom repository | configuration, project-model or command-line parsing | REQ-9518 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/lifecycle_tests.rs::custom_local_repository_preserves_reactor_edges_and_coordinates` |
//! | The Maven process port receives the selected launcher, environment, ordered arguments, daemon settings and repository fallback. | port contract | REQ-9514 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/lifecycle.rs::maven_runner_unit_forwards_goals_and_options_as_one_request` |
//! | Failed process output is retained, and timeout, cancellation, missing JVM and invocation errors propagate. | port contract | REQ-1130 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/lifecycle.rs::maven_runner_unit_plain_launcher_retains_output_and_propagates_port_errors` |
//! | A failed repository lookup that ends the sync is not cached; a confirmed repository is reused. | port contract | REQ-9518 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/toolchain.rs::maven_runner_unit_repository_evaluation_is_cached_only_after_a_verdict` |
//! | A timed-out recovery removes the temporary report without caching a fallback. | an error path that no source file can reach | REQ-1130 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/toolchain.rs::maven_runner_unit_recovery_timeout_does_not_cache_a_fallback` |
//! | Local SNAPSHOT fallback prefers the exact regular archive and orders timestamped variants by build number numerically. | pure algorithm | REQ-9518 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/effective.rs::maven_runner_unit_snapshot_fallback_selects_latest_regular_archive` |
//! | Generated-root discovery requires a source file even when a directory's name has a source extension. | an error path that no source file can reach | REQ-1134 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/generated.rs::maven_unit_generated_roots_require_source_files_not_directory_names` |
//! | Explicit reactor class directories outrank another module's build-directory prefix. | configuration, project-model or command-line parsing | REQ-9518 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/pom.rs::maven_unit_explicit_sibling_output_directory_outranks_build_directory_prefix` |
//! | An alias to an explicit test output retains the producing compilation identity. | configuration, project-model or command-line parsing | REQ-9518 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/pom.rs::maven_unit_custom_test_output_directory_alias_retains_compilation_identity` |
//! | One model run asks Maven for the effective POM and dependency reports with the build cache disabled. | port contract | REQ-9518 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/lifecycle_tests.rs::the_model_is_read_in_one_maven_run` |
//! | Synthetic recovery isolates coordinate versions and classifiers and retains unproven dependencies. | port contract | REQ-9759 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/recovery.rs::one_recovery_invocation_isolates_versions_classifiers_and_unknown_failures` |
//! | A missing generated copy can use only a unique untransformed internal source directory, with its exclusions. | pure algorithm | REQ-1134 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/ant.rs::maven_unit_copy_recovery_requires_unique_untransformed_internal_source` |
//! | An unpacked test JAR uses the default tests classifier unless explicitly overridden. | configuration, project-model or command-line parsing | REQ-9518 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/ant.rs::maven_unit_unpack_uses_the_maven_default_test_jar_classifier` |
//! | A generated-root alias cannot steal a declared root or duplicate discovery through a cycle. | pure algorithm | REQ-1134 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/generated.rs::maven_unit_generated_aliases_reserve_declared_compilation_roots` |
//! | A reactor dependency applies inherited exclusions to local and external descendants along each path. | pure algorithm | REQ-9518 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/effective.rs::maven_unit_reactor_dependency_exclusions_follow_each_resolution_path` |
//! | Synthetic resolution proves only an artifact of the requested extension. | configuration, project-model or command-line parsing | REQ-9759 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/effective.rs::maven_unit_resolver_reports_require_matching_artifact_extension` |
//! | A non-project XML document and unreadable descriptors cannot invent reactor modules. | configuration, project-model or command-line parsing | REQ-1138 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/reactor.rs::maven_unit_reactor_ignores_non_project_xml_and_unreadable_descriptors` |
//! | A stale report that cannot be removed prevents a new Maven invocation. | an error path that no source file can reach | REQ-9518 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/failure.rs::maven_unit_model_run_does_not_invoke_maven_if_a_stale_report_cannot_be_removed` |
//! | Recovery aborts when its old synthetic reactor cannot be removed, and never reads a previous dependency report. | port contract using a shared substitute | REQ-9518 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/effective.rs::maven_unit_fallback_reactor_does_not_consume_stale_reports` |
//! | Unbound compiler executions cannot override the outputs, compiler settings, excludes, toolchains, or generated sources of active executions. | configuration, project-model or command-line parsing | REQ-9760 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/pom.rs::maven_unit_unbound_compiler_executions_do_not_override_active_configuration` |
//! | Model runs remove stale effective POM and module dependency reports before launching Maven. | port contract | REQ-9518 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/failure.rs::maven_unit_model_run_discards_stale_reports_even_when_maven_writes_nothing` |
//! | A model run missing a usable effective POM preserves Maven error lines. | an error path that no source file can reach | REQ-1142 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/failure.rs::a_broken_pom_fails_with_its_error_lines` |
//! | A model run missing a usable effective POM recognizes an unreachable repository. | an error path that no source file can reach | REQ-1140 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/failure.rs::an_unreachable_repository_suggests_an_offline_sync` |
//! | A timeout stops model extraction and dependency recovery before publication. | an error path that no source file can reach | REQ-1130 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/failure.rs::a_model_run_past_the_timeout_fails_the_sync` |
//! | A missing JVM in recovery stops model extraction before publication. | an error path that no source file can reach | REQ-1131 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/failure.rs::a_best_effort_run_without_a_jvm_fails_the_sync` |
//! | An unchanged reactor with a sibling dependency requests compile without javac and no later generation phase. | port contract | REQ-9523 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/freshness_public.rs::an_unchanged_reactor_with_a_sibling_dependency_stops_at_compile` |
//! | A change to a custom POM file invalidates generation and processor compilation. | port contract | REQ-9512 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/freshness.rs::a_changed_custom_pom_file_generates_and_compiles` |
//! | Filtered reports survive unproven recovery while tree coordinates retrieve missing archives. | port contract | REQ-9518 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/recovery_public.rs::the_resolve_run_fetches_a_trees_jars_and_filtered_lists_survive` |
//! | Missed source generation excludes consumers of an unbuilt reactor Maven plugin. | port contract | REQ-9518 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/recovery_public.rs::generate_missed_sources_skips_modules_using_unbuilt_reactor_plugins` |
//! | Processor fallback proves main and test compilation availability independently. | port contract | REQ-1134 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/processor_availability.rs::reactor_processor_outputs_follow_compile_phase_availability` |
//! | A skipped processor compile requires generated outputs only for compilations owning Java inputs. | port contract | REQ-1134 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/processor_availability.rs::skipped_processor_phase_requires_an_output_only_for_compilations_with_inputs` |
//! | Main and test compiler settings retain independent Java release and Kotlin versions and test javac options. | configuration, project-model or command-line parsing | REQ-9512 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/compilation_tests.rs::sync_maven_populates_test_compilation_release_and_args` |
//! | Maven module-info and manifest plugins supply Java module names, omitting unresolved variables. | configuration, project-model or command-line parsing | REQ-6964 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/compilation_tests.rs::sync_maven_extracts_plugin_declared_java_module_names` |
//! | A reactor sibling's processor service triggers compilation before the sibling archive exists. | port contract | REQ-9516 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/compilation_tests.rs::extra_compile_execution_and_same_reactor_source_processor` |
//! | Source roots borrowed from sibling directories become normalized workspace-relative paths. | configuration, project-model or command-line parsing | REQ-1127 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/compilation_tests.rs::sync_maven_resolves_a_sibling_source_directory` |
//! | An unfiltered extra compile takes its root, removing dangling default compilation dependencies. | pure algorithm | REQ-9760 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/compilation_tests.rs::an_unfiltered_extra_execution_that_takes_mains_root_leaves_no_dangling_edge` |
//! | A default or extra execution's explicit javac output overrides the configured class directory. | configuration, project-model or command-line parsing | REQ-9518 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/compilation_tests.rs::maven_sync_persists_default_execution_and_explicit_dash_d_overrides` |
//! | A missed dependency list is reconstructed from the module's tree with a lifecycle-less recovery invocation. | port contract | REQ-9518 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/lifecycle_tests.rs::a_module_the_model_run_missed_gets_its_classpaths_from_its_tree` |
//! | An aliased workspace root retains all reactor modules and relative Java and Kotlin source roots and edges. | configuration, project-model or command-line parsing | REQ-1127 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/lifecycle_tests.rs::maven_sync_retains_modules_and_relativizes_missing_roots_through_workspace_alias` |
//! | Kotlin test KAPT roots and test-scoped archives remain with the test compilation. | configuration, project-model or command-line parsing | REQ-1134 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/lifecycle_tests.rs::maven_sync_keeps_kotlin_test_kapt_roots_out_of_main_compilation` |
//! | Main and test Groovy stubs and their dependencies retain their respective compilation ownership. | configuration, project-model or command-line parsing | REQ-1134 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/lifecycle_tests.rs::maven_sync_assigns_groovy_test_stubs_to_test_compilation` |
//! | A reactor report renders complete module edges, source levels and ordered test classpaths. | configuration, project-model or command-line parsing | REQ-9995 | `tests/sync-models/maven-reactor/` |
//! | Malformed dependency reports do not establish an empty classpath. | pure algorithm | REQ-9518 | `tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/tree.rs::unreadable_report_content_does_not_claim_an_empty_classpath` |

pub mod ant;
pub mod build;
pub mod compiler;
pub mod effective;
pub mod extras;
pub mod generated;
mod model_run;
pub mod pom;
pub mod reactor;
pub mod recovery;
pub mod runner;
pub mod toolchain;
pub mod tree;
pub mod unpacked;
pub mod version;

use std::path::{Path, PathBuf};

use rustc_hash::{FxHashMap, FxHashSet};

pub use build::package_modules_with_process;
use vlie_sync_core::Extracted;
use vlie_sync_core::options::{SyncError, SyncOptions};

use build::{ModelLifecycle, compile_processors, model_lifecycle};
use generated::{
    ModuleSourceRoots, UnverifiedLifecycle, generated_sources_incomplete, module_source_roots,
};
use pom::{module_coordinates, module_id};
use recovery::reactor_classpaths;
use runner::{MavenRunner, best_effort, find_maven};
use toolchain::{HostJdk, LocalRepository, Toolchains, dependency_config};
use unpacked::resolve_unpacked_archives;
use vlie_sync_core::config::{
    ClasspathItem, CompilerConfig, CompilerOutput, DependencyConfig, DependencyRef, FailedBuild,
    ModuleConfig, ModuleDepConfig, ProjectConfig,
};

/// The file, beside each module, its dependency list is written to.
pub const DEPENDENCY_LIST: &str = ".vlie/dependencies.txt";

/// Read a Maven input or report through the regular-file adapter, retaining
/// the UTF-8 requirement of XML and dependency reports.
fn read_text(path: &Path) -> Option<String> {
    String::from_utf8(vlie_project_model::regular_file::read(path).ok()?).ok()
}

/// Delete an old report before invoking Maven. Unreadable stale data must
/// not be mistaken for an output of a new Maven invocation.
fn remove_report(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

/// Turns off Maven's build cache extension for a model query.
pub(crate) const NO_BUILD_CACHE: &str = "-Dmaven.build.cache.enabled=false";

/// Skip properties for common verification plugins that otherwise abort source
/// generation or annotation processing on parent POMs before child modules run.
pub(crate) const VERIFICATION_SKIPS: &[&str] = &[
    "-Drat.skip=true",
    "-Denforcer.skip=true",
    "-Dcheckstyle.skip=true",
    "-Dspotless.check.skip=true",
    "-Dspotless.apply.skip=true",
    "-Danimal.sniffer.skip=true",
    "-Dforbiddenapis.skip=true",
    "-Djacoco.skip=true",
];

/// Extract a Maven model using the supplied process runner for its Maven
/// invocations. Launcher discovery and report files use the build root.
///
/// # Errors
/// Returns [`SyncError`] when Maven gives no usable model or the sync ends.
pub fn extract_with_process(
    root: &Path,
    options: &SyncOptions,
    process: &dyn vlie_core::ProcessRunner,
) -> Result<Extracted, SyncError> {
    let mvn = find_maven(root, options)?;
    let root = vlie_project_model::trust::strip_verbatim_prefix(&root.canonicalize()?);
    let root = root.as_path();
    let fallback =
        vlie_sync_core::process::fallback_maven_local_repo(options.sync_environment(), root);
    let runner = MavenRunner::new(&mvn, root, options, process, fallback);

    let mut project = ProjectConfig {
        model_features: 0,
        module_edges_complete: None,
        included_builds: Vec::new(),
        failed_builds: Vec::new(),
        jar_pool: Vec::new(),
        working_set: Vec::new(),
        version: vlie_sync_core::config::PROJECT_CONFIG_VERSION,
        synced_at: None,
        build_system: Some("maven".into()),
        build_files: None,
        modules: Vec::new(),
    };

    let lifecycle = if options.resync || options.build {
        ModelLifecycle::Generate
    } else {
        model_lifecycle(root)
    };
    let generate = lifecycle == ModelLifecycle::Generate;

    let model_run::ModelRun {
        mut reactor,
        failure,
        downloads,
    } = model_run::run(&runner, &lifecycle)?;
    let root_failed = failure.is_some();
    if let Some(error) = failure {
        tracing::warn!(root = %root.display(), %error, "Maven failed for some modules");
        project.failed_builds.push(FailedBuild {
            path: ".".into(),
            error,
            unresolved_only: false,
            downloads,
        });
    }
    for project in &mut reactor {
        project.dir = vlie_sync_inputs::build_inputs::resolved(&project.dir);
        project.build_dir = vlie_sync_inputs::build_inputs::resolved(&project.build_dir);
        project.paths_resolved = true;
    }
    reactor.retain(|project| project.dir.starts_with(root));

    let repository = std::cell::OnceCell::new();
    let local = LocalRepository {
        runner,
        path: &repository,
    };
    let mut recovered = reactor_classpaths(&reactor, generate, &local)?;
    options.check_cancelled()?;
    // Artifact paths need the actual repository root for their coordinates.
    // Recovery may already have evaluated it in its own Maven invocation.
    if recovered
        .compile
        .iter()
        .chain(&recovered.test)
        .flatten()
        .flatten()
        .any(|entry| Path::new(entry).extension().is_some())
        || reactor.iter().any(|p| {
            !p.unpacked_archives.is_empty()
                || !p.level.processor_path.is_empty()
                || !p.test_level.processor_path.is_empty()
                || p.extra_executions
                    .iter()
                    .any(|e| !e.level.processor_path.is_empty())
        })
    {
        local.ensure()?;
    }
    let toolchains = Toolchains::read(options.sync_environment());
    let host = HostJdk::find(root, options)?;
    let processors = compile_processors(&local, &reactor, &recovered, &host, &toolchains)?;

    let unpacked_cache = root.join(".vlie/unpacked");
    let ids: Vec<String> = reactor.iter().map(|p| module_id(root, &p.dir)).collect();
    let reactor_index = pom::ReactorIndex::new(&reactor);
    let mut pool = JarPool::default();
    for (index, project_info) in reactor.iter().enumerate() {
        options.check_cancelled()?;
        let ModuleSourceRoots {
            roots: source_roots,
            default_roots,
            extra_roots,
        } = module_source_roots(
            root,
            project_info,
            &vlie_sync_inputs::hashes::DiskBuildDiscoverySource,
        );

        let compile_recovered = recovered.compile.get(index).is_some_and(Option::is_some);
        let test_recovered = recovered.test.get(index).is_some_and(Option::is_some);
        let mut compile_entries = recovered
            .compile
            .get(index)
            .cloned()
            .flatten()
            .unwrap_or_default();
        let mut test_entries = recovered
            .test
            .get(index)
            .cloned()
            .flatten()
            .unwrap_or_default();
        let (compile_unpacked, test_unpacked) =
            resolve_unpacked_archives(&project_info.unpacked_archives, &local, &unpacked_cache);
        for archive in compile_unpacked {
            if !compile_entries.contains(&archive) {
                compile_entries.push(archive);
            }
        }
        for archive in test_unpacked {
            if !test_entries.contains(&archive) {
                test_entries.push(archive);
            }
        }
        let mut dependency_refs: Vec<DependencyRef> = Vec::new();
        let mut seen_dep_refs: FxHashSet<usize> = FxHashSet::default();
        let mut module_deps: Vec<ModuleDepConfig> = Vec::new();
        let mut seen_module_deps: FxHashSet<(usize, Option<String>)> = FxHashSet::default();
        let mut orders: [Vec<ClasspathItem>; 2] = [Vec::new(), Vec::new()];
        orders[1].push(ClasspathItem::Compilation {
            module: ids[index].clone(),
            compilation: "main".into(),
        });
        for (slot, (scope, entries)) in [("compile", &compile_entries), ("test", &test_entries)]
            .into_iter()
            .enumerate()
        {
            for path in entries {
                if let Some((sibling, compilation)) =
                    reactor_index.lookup(&reactor, Path::new(path), local.evaluated_path())
                {
                    if sibling != index {
                        if seen_module_deps.insert((sibling, compilation.clone())) {
                            module_deps.push(ModuleDepConfig {
                                id: ids[sibling].clone(),
                                scope: scope.to_string(),
                                exported: false,
                                compilation: compilation.clone(),
                            });
                        }
                        orders[slot].push(ClasspathItem::Compilation {
                            module: ids[sibling].clone(),
                            compilation: compilation.unwrap_or_else(|| "main".into()),
                        });
                    }
                    continue;
                }
                if let Some(dependency) = dependency_config(path, scope, local.evaluated_path()) {
                    let at = pool.intern(dependency);
                    if seen_dep_refs.insert(at) {
                        dependency_refs.push(DependencyRef {
                            index: at,
                            scope: scope.to_string(),
                        });
                    }
                    orders[slot].push(ClasspathItem::Archive { index: at });
                }
            }
        }

        let level = &project_info.level;
        let mut java_compiler_args = level.javac_args(&local);
        if level.preview && !java_compiler_args.iter().any(|a| a == "--enable-preview") {
            java_compiler_args.push("--enable-preview".to_string());
        }
        let main_compiler_args = java_compiler_args.clone();
        let compiler = (level.release.is_some()
            || level.source.is_some()
            || !java_compiler_args.is_empty()
            || project_info.kotlin_options.present)
            .then(|| CompilerConfig {
                java_release: level.release,
                java_source: level.source,
                java_target: None,
                kotlin_version: project_info.kotlin_options.version.clone(),
                kotlin_api_version: project_info.kotlin_options.api.clone(),
                kotlin_language_version: project_info.kotlin_options.language.clone(),
                kotlin_plugin_ids: project_info.kotlin_options.plugin_ids.clone(),
                annotation_processors: Vec::new(),
                java_compiler_args,
                java_compiler_command_line: false,
                kotlin_compiler_args: project_info.kotlin_options.args.clone(),
            });

        let path = project_info
            .dir
            .strip_prefix(root)
            .map(|p| p.to_string_lossy().replace(std::path::MAIN_SEPARATOR, "/"))
            .unwrap_or_default();
        let unresolved_dependencies = recovered
            .unresolved
            .get_mut(index)
            .map(std::mem::take)
            .unwrap_or_default();
        let mut module = ModuleConfig {
            dependency_refs,
            id: ids[index].clone(),
            display_name: Some(if path.is_empty() {
                ".".into()
            } else {
                path.clone()
            }),
            path: Some(if path.is_empty() { ".".into() } else { path }),
            source_roots,
            dependencies: Vec::new(),
            module_deps,
            exported_classpath: Vec::new(),
            exported_classpath_incomplete: false,
            unresolved_dependencies,
            compiler,
            compilations: Vec::new(),
            java_module: None,
            declared_java_module: project_info.declared_java_module.clone(),
            coordinates: module_coordinates(&project_info.coordinates),
        };
        let classpath_known = [compile_recovered, test_recovered];
        if classpath_known.contains(&false)
            && module.unresolved_dependencies.is_empty()
            && !(root_failed && module.path.as_deref() == Some("."))
        {
            project.failed_builds.push(FailedBuild {
                path: module.path.clone().unwrap_or_else(|| ".".into()),
                error: "Maven did not resolve the module's classpath".into(),
                unresolved_only: false,
                downloads: Vec::new(),
            });
        }
        let mut compilations = module.effective_compilations();
        // An execution that compiles every file of a root takes it from the
        // default compilations. One that selects files leaves them the roots
        // they had and only keeps out the roots no default compilation had.
        let mut extra_root_set: FxHashSet<&str> = FxHashSet::default();
        for (extra, roots) in project_info.extra_executions.iter().zip(&extra_roots) {
            for root_path in roots {
                if extra.filter.is_none() || !default_roots.contains(root_path) {
                    extra_root_set.insert(root_path);
                }
            }
        }
        if !extra_root_set.is_empty() {
            for compilation in &mut compilations {
                compilation
                    .source_roots
                    .retain(|r| !extra_root_set.contains(r.as_str()));
            }
            compilations.retain(|c| !c.source_roots.is_empty());
            // A compilation that took a root from every other one leaves its
            // dependents with no edge to the ones that are gone.
            let surviving: FxHashSet<String> =
                compilations.iter().map(|c| c.name.clone()).collect();
            for compilation in &mut compilations {
                compilation.depends_on.retain(|d| surviving.contains(d));
                compilation
                    .friend_compilations
                    .retain(|d| surviving.contains(d));
            }
        }
        let has_main = compilations.iter().any(|c| c.name == "main");
        let has_test = compilations.iter().any(|c| c.name == "test");
        let main_scopes = compilations
            .iter()
            .find(|c| c.name == "main")
            .map(|c| c.scopes.clone())
            .unwrap_or_else(|| vec!["compile".into()]);
        let test_scopes = compilations
            .iter()
            .find(|c| c.name == "test")
            .map(|c| c.scopes.clone())
            .unwrap_or_else(|| vec!["compile".into(), "test".into()]);
        let main_classpath = classpath_known[0].then(|| orders[0].clone());
        let test_classpath = classpath_known[1].then(|| {
            let mut cp = orders[1].clone();
            if !has_main && !cp.is_empty() {
                cp.remove(0);
            }
            cp
        });
        // Dependency recovery cannot prove that the original lifecycle ran.
        // If it did not reach reporting, consult each declared output after
        // all generation and compilation attempts have finished.
        let generation_unverified =
            !generate || (root_failed && !recovered.lifecycle_reached[index]);
        for compilation in &mut compilations {
            let slot = usize::from(compilation.name == "test");
            let kind = if slot == 1 { "test" } else { "source" };
            compilation.generated_sources_incomplete = generated_sources_incomplete(
                project_info,
                &module,
                compilation,
                generation_unverified.then_some(UnverifiedLifecycle {
                    kind,
                    shared_outputs: true,
                }),
                (processors[index].defaults[slot] && !processors[index].verified[slot])
                    .then_some(project_info.processor_outputs[slot].as_path()),
                &vlie_sync_inputs::hashes::DiskBuildDiscoverySource,
            );
            let kotlin = &project_info.kotlin_options;
            // The effective POM already includes inherited plugin settings.
            compilation.kotlin_compiler_args = kotlin.executions[slot].clone();
            if slot == 1 {
                let test_level = &project_info.test_level;
                if test_level.release != level.release || test_level.source != level.source {
                    compilation.java_release = test_level.release;
                    compilation.java_source = test_level.source;
                }
                let mut test_args = test_level.javac_args(&local);
                if test_level.preview && !test_args.iter().any(|a| a == "--enable-preview") {
                    test_args.push("--enable-preview".to_string());
                }
                if test_args != main_compiler_args {
                    compilation.java_compiler_args = Some(test_args);
                }
            }
            compilation.java_home = project_info.toolchains[slot]
                .as_deref()
                .and_then(|spec| toolchains.home(spec))
                .or_else(|| {
                    host.compatible_toolchain(
                        module.release_of(compilation),
                        module.source_of(compilation),
                        &toolchains,
                    )
                });
            let effective_args = compilation
                .java_compiler_args
                .as_deref()
                .unwrap_or(&main_compiler_args);
            let effective_output = explicit_javac_output_dir(effective_args, &project_info.dir)
                .unwrap_or_else(|| project_info.outputs[slot].clone());
            compilation.java_output = Some(effective_output.to_string_lossy().into_owned());
            if project_info.kotlin {
                compilation.other_outputs.push(CompilerOutput {
                    compiler: "kotlinc".into(),
                    path: project_info.outputs[slot].to_string_lossy().into_owned(),
                });
            }
            for &compiler_name in &project_info.companion_compilers {
                if !compilation
                    .other_outputs
                    .iter()
                    .any(|o| o.compiler == compiler_name)
                {
                    compilation.other_outputs.push(CompilerOutput {
                        compiler: compiler_name.into(),
                        path: project_info.outputs[slot].to_string_lossy().into_owned(),
                    });
                }
            }
            if classpath_known[slot] {
                compilation.classpath = std::mem::take(&mut orders[slot]);
                if slot == 1 && !has_main {
                    compilation.classpath.remove(0);
                }
            }
        }
        let extra_main_names: Vec<String> = project_info
            .extra_executions
            .iter()
            .filter(|e| !e.is_test)
            .map(|e| e.name.clone())
            .collect();
        if !extra_main_names.is_empty()
            && let Some(test_comp) = compilations.iter_mut().find(|c| c.name == "test")
        {
            let mut deps = extra_main_names.clone();
            for existing in &test_comp.depends_on {
                if !deps.contains(existing) {
                    deps.push(existing.clone());
                }
            }
            test_comp.friend_compilations = deps.clone();
            test_comp.depends_on = deps;
        }
        for (extra_index, (extra, roots)) in project_info
            .extra_executions
            .iter()
            .zip(extra_roots)
            .enumerate()
        {
            let slot = usize::from(extra.is_test);
            let mut depends_on = Vec::new();
            if extra.is_test {
                depends_on.extend(extra_main_names.iter().cloned());
                if has_main {
                    depends_on.push("main".into());
                }
                if compilations.iter().any(|c| c.name == "test") {
                    depends_on.push("test".into());
                }
            } else if has_main {
                depends_on.push("main".into());
            }
            let mut extra_args = extra.level.javac_args(&local);
            if extra.level.preview && !extra_args.iter().any(|a| a == "--enable-preview") {
                extra_args.push("--enable-preview".to_string());
            }
            let extra_output = explicit_javac_output_dir(&extra_args, &project_info.dir)
                .or_else(|| extra.output.clone())
                .unwrap_or_else(|| project_info.outputs[slot].clone());
            let java_compiler_args = (extra_args != main_compiler_args).then_some(extra_args);
            let mut compilation = vlie_sync_core::config::CompilationConfig {
                kmp_variants: None,
                kmp_metadata_visibility: None,
                kmp_default_source_set: false,
                name: extra.name.clone(),
                source_roots: roots,
                source_filter: extra.filter.clone(),
                scopes: if extra.is_test {
                    test_scopes.clone()
                } else {
                    main_scopes.clone()
                },
                friend_module_compilations: Vec::new(),
                friend_compilations: if extra.is_test {
                    depends_on.clone()
                } else {
                    Vec::new()
                },
                depends_on,
                target_platform: Default::default(),
                kmp_depends_on: Vec::new(),
                kotlin_compiler_args: None,
                java_release: extra.level.release.or(level.release),
                java_source: extra.level.source.or(level.source),
                java_compiler_args,
                java_compiler_command_line: false,
                java_home: project_info.toolchains[slot]
                    .as_deref()
                    .and_then(|spec| toolchains.home(spec))
                    .or_else(|| {
                        host.compatible_toolchain(
                            extra.level.release.or(level.release),
                            extra.level.source.or(level.source),
                            &toolchains,
                        )
                    }),
                java_output: Some(extra_output.to_string_lossy().into_owned()),
                other_outputs: Vec::new(),
                classpath: if extra.is_test {
                    test_classpath.clone().unwrap_or_default()
                } else {
                    main_classpath.clone().unwrap_or_default()
                },
                classpath_incomplete: false,
                generated_sources_incomplete: false,
            };
            let kind = if extra.is_test { "test" } else { "source" };
            let default_missing = if extra.is_test { !has_test } else { !has_main };
            compilation.generated_sources_incomplete = generated_sources_incomplete(
                project_info,
                &module,
                &compilation,
                generation_unverified.then_some(UnverifiedLifecycle {
                    kind,
                    shared_outputs: default_missing,
                }),
                (processors[index].extras[extra_index] && !processors[index].verified[slot])
                    .then_some(extra.processor_output.as_path()),
                &vlie_sync_inputs::hashes::DiskBuildDiscoverySource,
            );
            compilations.push(compilation);
        }
        module.compilations = compilations;
        project.modules.push(module);
    }
    project.jar_pool = pool.entries;
    project.module_edges_complete = Some(recovered.compile.iter().all(Option::is_some));
    Ok(Extracted {
        config: project,
        raw_output: None,
    })
}

/// The last `-d <dir>` passed in `args`, resolved against `module_dir`,
/// respecting javac's option-operand grammar and preserving verbatim path
/// spelling.
pub fn explicit_javac_output_dir(args: &[String], module_dir: &Path) -> Option<PathBuf> {
    let mut output = None;
    let mut i = 0;
    while i < args.len() {
        let word = args[i].as_str();
        if word == "-d" {
            if let Some(value) = args.get(i + 1) {
                let path = Path::new(value);
                let resolved = if path.is_absolute() {
                    path.to_path_buf()
                } else {
                    module_dir.join(path)
                };
                output = Some(compiler::normalize_pom_path(&resolved.to_string_lossy()));
            }
            i += 2;
        } else if vlie_core::javac_option_takes_value(word) {
            i += 2;
        } else {
            i += 1;
        }
    }
    output
}

#[derive(Default)]
struct JarPool {
    entries: Vec<DependencyConfig>,
    index: FxHashMap<String, usize>,
}

impl JarPool {
    fn intern(&mut self, dependency: DependencyConfig) -> usize {
        if let Some(&at) = self.index.get(&dependency.path) {
            return at;
        }
        let at = self.entries.len();
        self.index.insert(dependency.path.clone(), at);
        self.entries.push(dependency);
        at
    }
}
