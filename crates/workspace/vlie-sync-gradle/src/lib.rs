// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Gradle sync: invoke Gradle with an init script to extract the project model.

#[cfg(test)]
use vlie_test_support as _;

use std::path::Path;

mod generation;
mod invocation;
mod jvm;
mod model;
mod model_run;
mod report;
mod retry;
mod wrapper;

use invocation::bundled_gradle_init_script;

use invocation::invoke_gradle;
use jvm::Jvms;
use model::extract_model;
use wrapper::{find_gradle, wrapper_release};

use vlie_sync_core::Extracted;
use vlie_sync_core::options::{SyncError, SyncOptions};
use vlie_sync_core::refinement::ExtractionScope;

#[cfg(test)]
use generation::{GenerationOutcome, GenerationState, apply_generation_outcome, run_generation};
#[cfg(test)]
use invocation::{
    build_warnings, configure_test_gradle_command, missing_protoc_plugins, model_task_options,
    prefixed_lines,
};
#[cfg(test)]
use jvm::{
    discover_java_installations, discover_java_installations_under, java_home_at_least,
    java_home_below, managed_java_roots, required_jvm_major, toolchain_paths_arg,
    unsupported_class_major,
};
#[cfg(test)]
use model::{
    drop_javac_operands, drop_kotlin_dsl_roots, merge_buildsrc_model, pin_legacy_source_platform,
    recover_interrupted,
};
#[cfg(test)]
use std::process::Command;
#[cfg(test)]
use vlie_sync_core::config::ProjectConfig;
#[cfg(test)]
use vlie_sync_core::options::BuildTool;
#[cfg(test)]
use wrapper::GradleRelease;

/// Where, under a build's root, the init script writes the model a Gradle
/// run extracts, before the sync post-processes and promotes it.
const SYNC_OUTPUT: &str = ".vlie/sync-output.json";

/// Sync the Gradle build at `root` alone, with no build nested in it, and
/// write its model to `.vlie/project.json`.
///
/// Uses a Gradle init script that hooks into the Tooling API to extract
/// the resolved model. The model returned is the one written, the user's
/// working set included (REQ-9907). Under [`SyncOptions::resync`] the model
/// an earlier sync left is removed first, so a resync that fails leaves none
/// (REQ-8698).
///
/// # Errors
///
/// A [`SyncError`] when the sync wrote no model: no Gradle, no JVM, a Gradle
/// that ran past [`SyncOptions::timeout`], or one that wrote no model.
#[cfg(test)]
fn sync_gradle(root: &Path, options: &SyncOptions) -> Result<ProjectConfig, SyncError> {
    sync_gradle_on(root, options, &Jvms::of_host(options.sync_environment()))
}

/// [`sync_gradle`] with the JVMs it may run Gradle on.
#[cfg(test)]
fn sync_gradle_on(
    root: &Path,
    options: &SyncOptions,
    jvms: &Jvms,
) -> Result<ProjectConfig, SyncError> {
    let options = options
        .clone()
        .with_trust_policy(vlie_project_model::TrustPolicy::ClientTrusted);
    vlie_sync_core::sync_alone(root, &options, || {
        extract_on(root, &options, jvms, ExtractionScope::Root)
    })
}

#[cfg(test)]
pub(crate) struct GradleOnlyBackend;

#[cfg(test)]
impl vlie_sync_core::SyncBackend for GradleOnlyBackend {
    fn extract(
        &self,
        root: &Path,
        options: &SyncOptions,
        build_system: vlie_project_model::BuildSystem,
        scope: ExtractionScope,
        _input_hashes: &std::collections::BTreeMap<String, String>,
    ) -> Result<Extracted, SyncError> {
        match build_system {
            vlie_project_model::BuildSystem::Gradle => extract(root, options, scope),
            _ => Err(SyncError::NoBuild),
        }
    }
}

#[cfg(test)]
pub(crate) fn sync_gradle_full(
    root: &Path,
    options: &SyncOptions,
) -> Result<ProjectConfig, SyncError> {
    vlie_sync_core::sync_locked(
        root,
        options,
        Some(vlie_project_model::BuildSystem::Gradle),
        &GradleOnlyBackend,
    )
}

/// The model of the Gradle build at `root` alone, which the caller writes:
/// its [`Extracted::raw_output`] is the `sync-output.json` Gradle wrote it
/// to.
///
/// # Errors
///
/// A [`SyncError`] when Gradle gave no model.
pub fn extract(
    root: &Path,
    options: &SyncOptions,
    scope: ExtractionScope,
) -> Result<Extracted, SyncError> {
    extract_on(
        root,
        options,
        &Jvms::of_host(options.sync_environment()),
        scope,
    )
}

/// [`extract`] with the JVMs it may run Gradle on.
fn extract_on(
    root: &Path,
    options: &SyncOptions,
    jvms: &Jvms,
    scope: ExtractionScope,
) -> Result<Extracted, SyncError> {
    let gradle = find_gradle(root, options)?;
    let result = extract_on_binary(root, options, jvms, &gradle, scope);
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
        return extract_on_binary(root, options, jvms, &selected.binary, scope);
    }
    result
}

fn extract_on_binary(
    root: &Path,
    options: &SyncOptions,
    jvms: &Jvms,
    gradle: &Path,
    scope: ExtractionScope,
) -> Result<Extracted, SyncError> {
    let script = bundled_gradle_init_script()?;
    let mut java_home = jvms.default.clone();
    let result = extract_model(root, options, jvms, gradle, &script, &mut java_home, scope);
    // Stop only daemons that this sync created, even if extraction failed.
    if script.registry().is_dir() {
        let _ = invoke_gradle(
            gradle,
            &[script.registry_option(), "--stop".into(), "--quiet".into()],
            root,
            &java_home,
            &options.cleanup_options(),
        );
    }
    result
}

#[cfg(test)]
mod capture_tests;

#[cfg(test)]
mod compiler_tests;

#[cfg(all(test, unix))]
mod failure_tests;

#[cfg(test)]
mod generation_integration_tests;

#[cfg(test)]
mod invocation_tests;

#[cfg(test)]
mod java_classpath_tests;

#[cfg(test)]
mod jvm_discovery_tests;

#[cfg(test)]
mod jvm_retry_tests;

#[cfg(test)]
mod kmp_export_tests;

#[cfg(test)]
mod kotlin_model_tests;

#[cfg(test)]
mod kotlin_settings_tests;

#[cfg(test)]
mod model_tests;

#[cfg(test)]
mod output_tests;

#[cfg(test)]
mod resolution_tests;

#[cfg(test)]
mod test_support;

#[cfg(test)]
mod wrapper_tests;
