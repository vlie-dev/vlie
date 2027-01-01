// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Pure project configuration, convention detection, `.vlie/project.json`
//! model schema, trust store, and cache identity for the Vlie platform.
//!
//! This crate carries no build-tool runners and no XML parser; build sync
//! runtimes live in `vlie-sync-core` and `vlie-sync-{maven,gradle,bazel}`.

#[cfg(test)]
use vlie_test_support as _;

pub mod cache_identity;
pub mod config;
pub mod convention;
pub mod detector;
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
