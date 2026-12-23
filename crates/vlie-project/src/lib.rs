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
//! Tier 2 (`vlie sync`) invokes Gradle/Maven to extract the full resolved project model.

pub mod config;
pub mod convention;
pub mod detector;
pub mod format;
pub mod resolve;
pub mod sync;
pub mod trust;
pub mod wrapper;

pub use config::{
    AnalysisSection, CONFIG_FILE_NAME, Config, ConfigError, ExtensionsSection, LintSection,
    ProjectSection, RuleSetting, SUPPORTED_SCHEMA_VERSION, find_config_file, load, load_from,
    parse,
};
pub use convention::{SourceLanguage, SourceRootEntry, SourceRootKind};
pub use detector::{ConventionModel, ConventionModule, JavaVersion, detect_project};
pub use format::{
    FormatConfigError, FormatConfigs, FormatOverrides, FormatSection, FormatSettings,
    editorconfig_overrides, normalize_path,
};
pub use resolve::{
    ResolveError, ResolvedClasspath, ResolvedJar, UnresolvedArchive, compute_jar_hash,
    resolve_classpath,
};
pub use sync::{
    BuildSystemOverride, BuildTool, CaptureMode, ClasspathItem, CompilationConfig, CompilerOutput,
    FailedBuild, JavaModulePlacement, ModelSyncOutcome, ModelViolation, ModuleConfig,
    ModuleCoordinates, ProjectConfig, ProjectConfigError, SyncCheckMode, SyncError, SyncOptions,
    collect_build_file_hashes, ensure_model_current, load_project_config, selected_jdk_in, sync,
    sync_gradle, sync_maven, untrusted_refusal, write_project_config,
};
pub use trust::{
    TRUST_FILE_NAME, TrustError, TrustPolicy, TrustedWorkspace, is_workspace_trusted,
    is_workspace_trusted_in, list_trusted_workspaces, list_trusted_workspaces_in, revoke_workspace,
    revoke_workspace_in, trust_workspace, trust_workspace_in,
};
pub use wrapper::{BuildSystem, WrapperKind, find_wrapper};
