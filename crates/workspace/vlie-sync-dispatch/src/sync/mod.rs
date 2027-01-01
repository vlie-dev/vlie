// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Build system sync dispatcher combining Gradle, Maven, and Bazel backends.

#[cfg(all(test, unix))]
mod jdk_sync_tests;
#[cfg(all(test, unix))]
mod nested_tests;

use std::collections::BTreeMap;
use std::path::Path;

use vlie_project_model::refinement::ExtractionScope;
use vlie_project_model::wrapper::BuildSystem;
use vlie_sync_core::driver::{Extracted, SyncBackend};

pub use vlie_sync_core::capture;
pub use vlie_sync_core::{
    BuildSystemOverride, BuildTool, CaptureMode, ClasspathItem, CompilationConfig,
    CompilationReference, CompilerConfig, CompilerOutput, DEFAULT_BUILD_TIMEOUT,
    DependencyConfig, DependencyRef, DownloadFailure, DownloadFailureKind, EnvironmentError,
    EnvironmentImport, FailedBuild, JavaModulePlacement, Launcher, LauncherInspection,
    LauncherJvm, MODEL_FEATURES, ModelInspection, ModelSyncOutcome, ModelViolation,
    ModuleConfig, ModuleCoordinates, ModuleDepConfig, PROJECT_CONFIG_VERSION, ProjectConfig,
    ProjectConfigError, Proxy, SourceFilter, SourceRootConfig, SyncCheckMode, SyncEnvironment,
    SyncError, SyncOptions, SyncStart, excluded_by, inspect_launcher, inspect_launcher_jvm,
    inspect_launcher_jvm_in, inspect_model, last_capture_mode, load_project_config,
    needs_automatic_sync, needs_first_sync, selected_jdk_in, settings_file, tool_proxy,
    trust_grant_remedy, try_reuse_template, untrusted_refusal, variable_proxy,
    write_project_config,
};
pub use vlie_sync_inputs::{
    BuildInput, BuildInputs, Freshness, InputChange, StaleInput, build_file_for,
    build_input_path, check_model, collect_build_file_hashes, folder_holding, hash_build_input,
    is_build_input, model_freshness, referenced_build_inputs, stale_anchors,
};
#[cfg(test)]
use vlie_sync_core::{jdk, options};

/// Multi-tool sync backend dispatching to `vlie-sync-gradle`,
/// `vlie-sync-maven`, and `vlie-sync-bazel`.
pub(crate) struct FullSyncBackend;

impl SyncBackend for FullSyncBackend {
    fn extract(
        &self,
        root: &Path,
        options: &SyncOptions,
        build_system: BuildSystem,
        scope: ExtractionScope,
        input_hashes: &BTreeMap<String, String>,
    ) -> Result<Extracted, SyncError> {
        match build_system {
            BuildSystem::Gradle => vlie_sync_gradle::extract(root, options, scope),
            BuildSystem::Maven => vlie_sync_maven::extract(root, options),
            BuildSystem::Bazel => vlie_sync_bazel::extract(root, options, input_hashes),
            BuildSystem::Unknown => Err(SyncError::NoBuild),
        }
    }

    fn package_maven_modules(
        &self,
        root: &Path,
        modules: &[String],
        nested_rel: &str,
        options: &SyncOptions,
    ) -> Result<(), SyncError> {
        vlie_sync_maven::package_modules(root, modules, nested_rel, options)
    }
}

/// Check whether `.vlie/project.json` matches the workspace's current build
/// files and current sync feature level, and run a locked sync when stale
/// or first-sync mode is enabled (REQ-0678, REQ-0756, REQ-0757).
///
/// # Errors
///
/// Returns [`SyncError::Untrusted`] if the model is stale in an untrusted
/// workspace, [`SyncError::Cancelled`] if the caller cancels while another
/// sync holds the lock, or [`SyncError::IoError`] if locking
/// `.vlie/sync.lock` fails.
pub fn ensure_model_current(
    root: &Path,
    options: &SyncOptions,
    mode: SyncCheckMode,
) -> Result<ModelSyncOutcome, SyncError> {
    vlie_sync_core::ensure_model_current_with(root, options, mode, &FullSyncBackend)
}

/// Sync the project with the build tool `options` names, else the one the
/// workspace was last synced with, else the one its files name, with every
/// complete build nested inside it synced by its own tool and merged
/// (REQ-9762).
///
/// # Errors
///
/// Returns [`SyncError::NoBuild`] when no Gradle, Maven or Bazel build exists,
/// [`SyncError::Untrusted`] when the workspace is untrusted, or the underlying
/// build tool / I/O error.
pub fn sync(root: &Path, options: &SyncOptions) -> Result<ProjectConfig, SyncError> {
    vlie_sync_core::sync_locked(root, options, None, &FullSyncBackend)
}

/// Sync the build at `root` with Gradle, whatever tool its files name.
///
/// # Errors
///
/// Returns what [`sync`] returns for a Gradle build.
pub fn sync_gradle(root: &Path, options: &SyncOptions) -> Result<ProjectConfig, SyncError> {
    vlie_sync_core::sync_locked(root, options, Some(BuildSystem::Gradle), &FullSyncBackend)
}

/// Sync the build at `root` with Maven, whatever tool its files name.
///
/// # Errors
///
/// Returns what [`sync`] returns for a Maven build.
pub fn sync_maven(root: &Path, options: &SyncOptions) -> Result<ProjectConfig, SyncError> {
    vlie_sync_core::sync_locked(root, options, Some(BuildSystem::Maven), &FullSyncBackend)
}

/// Sync the build at `root` with Bazel, whatever tool its files name.
///
/// # Errors
///
/// Returns what [`sync`] returns for a Bazel build.
pub fn sync_bazel(root: &Path, options: &SyncOptions) -> Result<ProjectConfig, SyncError> {
    vlie_sync_core::sync_locked(root, options, Some(BuildSystem::Bazel), &FullSyncBackend)
}
