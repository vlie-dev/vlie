// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Gradle sync contracts with explicit tool and JVM environments.

use super::{isolated_options, sync_gradle_full};
use rustc_hash::FxHashMap;
use std::path::Path;
use std::process::Command;
use test_support::configure_test_gradle_command;
use vlie_sync_core::config::ProjectConfig;
use vlie_sync_core::options::{SyncError, SyncOptions};
use vlie_sync_core::raw_files::{SYNC_OUTPUT, state_path_for};
use vlie_sync_core::refinement::ExtractionScope;
use vlie_sync_gradle::generation::tasks::{collect_failed_generator_tasks, is_compile_task};
use vlie_sync_gradle::generation::{
    GenerationOutcome, GenerationState, apply_generation_outcome, collect_generator_deps,
    is_only_user_compile_failure, load_outcome, run_generation, save_outcome,
};
use vlie_sync_gradle::invocation::{
    build_warnings, bundled_gradle_init_script, invoke_gradle, missing_protoc_plugins,
    model_task_options, prefixed_lines,
};
use vlie_sync_gradle::jvm::{
    Jvms, discover_java_installations, discover_java_installations_under, java_home_at_least,
    java_home_below, managed_java_roots, required_jvm_major, toolchain_paths_arg,
    unsupported_class_major,
};
use vlie_sync_gradle::model::{
    drop_javac_operands, drop_kotlin_dsl_roots, merge_buildsrc_model, pin_legacy_source_platform,
    recover_interrupted,
};
use vlie_sync_gradle::wrapper::{GradleRelease, find_gradle};
use vlie_sync_gradle::{extract_with_runners, generation, retry};

/// Sync the Gradle build at `root` alone, with the supplied JVM candidates,
/// and write the model without building nested projects.
fn sync_gradle_on(
    root: &Path,
    options: &SyncOptions,
    jvms: &Jvms,
) -> Result<ProjectConfig, SyncError> {
    let options = isolated_options(&options.project_dir, options)
        .with_trust_policy(vlie_project_model::TrustPolicy::ClientTrusted);
    vlie_test_mocks::sync_backend::publish_extraction(root, &options, || {
        let cleanup_options = options.cleanup_options();
        let runner = vlie_sync_core::tool::TimedProcessRunner::new(&options);
        let cleanup = vlie_sync_core::tool::TimedProcessRunner::new(&cleanup_options);
        vlie_sync_gradle::extract_on_with_process(
            root,
            &options,
            jvms,
            ExtractionScope::Root,
            &runner,
            &cleanup,
        )
    })
}

mod capture_tests;
mod generation_integration_tests;
mod generation_tests;
mod invocation_tests;
mod jvm_discovery_tests;
mod jvm_retry_tests;
mod model_tests;
mod output_tests;
mod resolution_output_tests;
mod retry_tests;
mod test_support;
mod wrapper_tests;
