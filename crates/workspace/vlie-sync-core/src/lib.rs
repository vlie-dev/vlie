// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared build-sync runtime, classpath resolution, capture kit, and nested
//! build merging for the Vlie platform.

#[cfg(test)]
use vlie_test_support as _;

pub mod build_inputs;
pub mod capture;
pub mod capture_policy;
pub use vlie_project_model::completeness;
pub mod download;
pub mod driver;
pub mod environment;
pub mod fingerprint;
pub mod first;
pub mod flight;
pub mod freshness;
pub mod hashes;
pub mod input_hash;
pub mod inputs;
pub mod inspection;
pub mod jdk;
#[cfg(all(test, unix))]
mod jdk_tests;
pub mod model_file;
pub mod nested;
pub mod network;
pub mod options;
pub mod process;
pub mod raw_files;
pub mod redact;
pub mod resolve;
pub mod run;
pub mod selection;
pub use selection::{detect_build_system, selected_build_system};
pub mod template;
pub mod tool;

pub use vlie_project_model::model as config;
pub use vlie_project_model::refinement;

pub use build_inputs::{BuildInputs, build_file_for, folder_holding, resolved as build_input_path};
pub use capture_policy::last_capture_mode;
pub use config::{
    ClasspathItem, CompilationConfig, CompilationReference, CompilerConfig, CompilerOutput,
    DependencyConfig, DependencyRef, FailedBuild, JavaModulePlacement, MODEL_FEATURES,
    ModuleConfig, ModuleCoordinates, ModuleDepConfig, PROJECT_CONFIG_VERSION, ProjectConfig,
    SourceFilter, SourceRootConfig, excluded_by,
};
pub use download::{DownloadFailure, DownloadFailureKind};
pub use driver::{
    Extracted, ModelSyncOutcome, SyncBackend, SyncCheckMode, build_nested_model,
    ensure_model_current_with, ensure_workspace_trusted, sync_alone, sync_locked,
    trust_grant_remedy, try_reuse_template, untrusted_refusal,
};
pub use environment::{EnvironmentError, EnvironmentImport, SyncEnvironment};
pub use first::needs_first_sync;
pub use flight::InFlight;
pub use freshness::{Freshness, StaleInput, check_model, model_freshness, stale_anchors};
pub use hashes::{collect_build_file_hashes, is_build_input, referenced_build_inputs};
pub use input_hash::{BuildInput, InputChange, hash_build_input};
pub use inspection::{
    Launcher, LauncherInspection, ModelInspection, inspect_launcher, inspect_model,
    needs_automatic_sync,
};
pub use jdk::{LauncherJvm, inspect_launcher_jvm, inspect_launcher_jvm_in, selected_jdk_in};
pub use model_file::{ProjectConfigError, load_project_config, write_project_config};
pub use network::{Proxy, settings_file, tool_proxy, variable_proxy};
pub use options::BuildTool as BuildSystemOverride;
pub use options::{
    BuildTool, CaptureMode, DEFAULT_BUILD_TIMEOUT, SyncError, SyncOptions, SyncStart,
};
pub use raw_files::drop_operands;
pub use refinement::ModelViolation;
pub use resolve::{
    ResolveError, ResolvedClasspath, ResolvedJar, UnresolvedArchive, compute_jar_hash,
    resolve_classpath,
};
