// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Applies a parsed `.vlie.toml` ([`vlie_project_model::Config`]) to the Salsa
//! workspace: turns `[project]` into a [`LanguageVersions`](vlie_salsa::LanguageVersions) default override
//! and `[lint]` into a [`DiagnosticsConfig`](vlie_salsa::DiagnosticsConfig).
//!
//! Parsing is Salsa-free (`vlie_project_model::config`); this module is the
//! Salsa-aware "application" half of the split documented in
//! `project/specs/SPC-0770-vlie-toml-configuration.md`.
//! Call after [`crate::bootstrap_workspace`] — it needs the per-module
//! `LanguageVersions::overrides` that bootstrap already populated.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use salsa::Setter;
use smol_str::SmolStr;
use vlie_core::TargetVersions;
use vlie_diagnostics::{LevelTable, PathLints, PathOverride};
use vlie_project_model::{Config, RuleSetting};
use vlie_salsa::{Baseline, DiagnosticsConfig, LanguageVersions, VlieDatabase};
use vlie_vfs::Vfs;

/// Overrides `db`'s [`LanguageVersions`] default with `config`'s
/// `[project].java_version`/`kotlin_version`, preserving whatever per-module
/// overrides bootstrap already recorded. A field `config` left unset takes
/// the built-in default for that language, not the one in force, so applying
/// a changed configuration drops a version the old one set (REQ-9950).
pub fn apply_language_versions(db: &mut VlieDatabase, config: &Config) {
    let built_in = TargetVersions::default();
    let java = config.project.java_version.unwrap_or(built_in.java);
    let kotlin = config.project.kotlin_version.unwrap_or(built_in.kotlin);
    if let Some(lv) = db.language_versions() {
        let current = lv.default(db);
        let detected = lv.detected_compiler(db).unwrap_or(current.java_compiler);
        let next = TargetVersions {
            java,
            kotlin,
            java_preview: current.java_preview,
            java_force_preview: current.java_force_preview,
            java_release: current.java_release,
            java_compiler: detected.max(java),
            kotlin_features: current.kotlin_features,
            kotlin_compiler: current.kotlin_compiler,
        };
        if current != next {
            lv.set_default(db)
                .with_durability(vlie_salsa::Durability::HIGH)
                .to(next);
        }
        if lv.detected_compiler(db) != Some(detected) {
            lv.set_detected_compiler(db)
                .with_durability(vlie_salsa::Durability::HIGH)
                .to(Some(detected));
        }
        return;
    }
    let detected = built_in.java_compiler;
    let default = TargetVersions {
        java,
        kotlin,
        java_compiler: detected.max(java),
        ..built_in
    };
    db.set_language_versions(
        LanguageVersions::builder(BTreeMap::new(), default)
            .detected_compiler(Some(detected))
            .durability(vlie_salsa::Durability::HIGH)
            .new(db),
    );
}

/// Apply workspace-wide refactoring options.
pub fn apply_refactor_options(db: &mut VlieDatabase, config: &Config) {
    db.set_rename_options(config.refactor.rename.options());
    db.set_extract_local_options(config.refactor.extract_local_variable.options());
}

/// Builds a [`DiagnosticsConfig`] from `config`'s `[lint]` table, for the
/// project in the folder `project_dir`.
///
/// `[lint.rules]`/`[lint.categories]` entries set to `"off"` become
/// `disabled_rules`/`disabled_categories`; entries set to a severity become
/// `severity_overrides`/`category_overrides`. `[lint.groups]` entries become
/// `group_overrides` (`None` for `"off"`, `Some(severity)` for a level).
/// `[lint].exclude` and `[[lint.overrides]]` become `path_lints`
/// ([`path_lints`]). Callers pass `min_severity`, the command line's
/// `--min-severity` floor, and `baseline`, the loaded baseline matcher from
/// `[lint].baseline` or `--baseline`.
pub fn diagnostics_config(
    db: &VlieDatabase,
    config: &Config,
    project_dir: &Path,
    min_severity: Option<vlie_diagnostics::Severity>,
    baseline: Option<Arc<Baseline>>,
) -> DiagnosticsConfig {
    let lint = &config.lint;
    let (disabled_rules, severity_overrides) = split_settings(&lint.rules);
    let (disabled_categories, category_overrides) = split_settings(&lint.categories);
    DiagnosticsConfig::builder(
        disabled_rules,
        disabled_categories,
        severity_overrides,
        category_overrides,
        lint.enabled
            .unwrap_or(vlie_core::config_defaults::LINT_ENABLED),
        lint.severity,
        min_severity,
    )
    .lint_generated(
        lint.generated
            .unwrap_or(vlie_core::config_defaults::LINT_GENERATED),
    )
    .rule_params(lint.rule_params.clone())
    .group_overrides(levels(&lint.groups))
    .path_lints(path_lints(config, project_dir))
    .baseline(baseline)
    .durability(vlie_salsa::Durability::MEDIUM)
    .new(db)
}

/// Builds a [`DiagnosticsConfig`] with empty path lints for callers that query
/// project-wide configured states without resolving filesystem paths.
pub(crate) fn diagnostics_config_without_paths(
    db: &VlieDatabase,
    config: &Config,
) -> DiagnosticsConfig {
    let lint = &config.lint;
    let (disabled_rules, severity_overrides) = split_settings(&lint.rules);
    let (disabled_categories, category_overrides) = split_settings(&lint.categories);
    DiagnosticsConfig::builder(
        disabled_rules,
        disabled_categories,
        severity_overrides,
        category_overrides,
        lint.enabled
            .unwrap_or(vlie_core::config_defaults::LINT_ENABLED),
        lint.severity,
        None,
    )
    .lint_generated(
        lint.generated
            .unwrap_or(vlie_core::config_defaults::LINT_GENERATED),
    )
    .rule_params(lint.rule_params.clone())
    .group_overrides(levels(&lint.groups))
    .path_lints(PathLints::default())
    .baseline(None)
    .durability(vlie_salsa::Durability::MEDIUM)
    .new(db)
}

/// The entries of `settings` that are `"off"`, and the levels of the others.
fn split_settings<K: Ord + Clone>(
    settings: &BTreeMap<K, RuleSetting>,
) -> (BTreeSet<K>, BTreeMap<K, vlie_diagnostics::Severity>) {
    let mut off = BTreeSet::new();
    let mut overrides = BTreeMap::new();
    for (key, setting) in settings {
        match setting.level() {
            None => {
                off.insert(key.clone());
            }
            Some(severity) => {
                overrides.insert(key.clone(), severity);
            }
        }
    }
    (off, overrides)
}

/// `settings` with each one as its level, `None` for `"off"`.
fn levels<K: Ord + Clone>(
    settings: &BTreeMap<K, RuleSetting>,
) -> BTreeMap<K, Option<vlie_diagnostics::Severity>> {
    settings
        .iter()
        .map(|(key, setting)| (key.clone(), setting.level()))
        .collect()
}

/// The canonical path of the folder `path` names, where an empty path, as the
/// parent of a bare file name is, names the current one.
fn canonical_folder(path: &Path) -> PathBuf {
    if path.as_os_str().is_empty() {
        Vfs::canonical_path(Path::new("."))
    } else {
        Vfs::canonical_path(path)
    }
}

/// `config` with the canonical path of its folder. The path it was loaded by
/// may name that folder differently: through a symbolic link, or on Windows
/// with and without the verbatim prefix.
fn canonical_settings(config: &Config) -> Config {
    Config {
        folder: config.folder.as_deref().map(canonical_folder),
        ..config.clone()
    }
}

/// Whether `a` and `b` hold the same settings, read from the same folder by
/// whatever paths.
pub fn same_settings(a: &Config, b: &Config) -> bool {
    let Config {
        schema_version,
        daemon_ignored,
        sync,
        project,
        lint,
        analysis,
        compiler,
        extensions,
        starlark,
        format,
        refactor,
        folder,
    } = a;
    *schema_version == b.schema_version
        && *daemon_ignored == b.daemon_ignored
        && *sync == b.sync
        && *project == b.project
        && *lint == b.lint
        && *analysis == b.analysis
        && *compiler == b.compiler
        && *extensions == b.extensions
        && *starlark == b.starlark
        && *format == b.format
        && *refactor == b.refactor
        && folder.as_deref().map(canonical_folder) == b.folder.as_deref().map(canonical_folder)
}

/// The settings a configuration gives one project. Two are equal when an
/// analysis under one serves the other: the settings and the folder they were
/// read from are the same, and so is what the path-scoped ones apply to. That
/// depends on the path the project was named by where the configuration lies
/// above a symbolic link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectSettings {
    config: Config,
    path_lints: PathLints,
}

impl ProjectSettings {
    /// The settings `config` gives the project `project_dir` names.
    pub fn new(config: &Config, project_dir: &Path) -> Self {
        Self {
            config: canonical_settings(config),
            path_lints: path_lints(config, project_dir),
        }
    }
}

/// The path-scoped settings of `config`'s `[lint]` table, with the folder
/// their globs are relative to: the one that holds the `.vlie.toml`.
///
/// Source files are known by their canonical path. A configuration found above
/// `project_dir` through a symlink has no such folder above them, so its globs
/// match the path from its folder to `project_dir`, then the path below it. The
/// name of `project_dir` alone decides that path: its nearest ancestor that is
/// the configuration's folder starts it, by whatever path the configuration
/// was loaded.
pub fn path_lints(config: &Config, project_dir: &Path) -> PathLints {
    let folder = config.folder.as_deref().unwrap_or(project_dir);
    let (mut root, mut prefix) = (canonical_folder(folder), SmolStr::default());
    let project = canonical_folder(project_dir);
    if !project.starts_with(&root) {
        let named = std::path::absolute(project_dir).unwrap_or_else(|_| project_dir.to_path_buf());
        if let Some(above) = named
            .ancestors()
            .find(|above| canonical_folder(above) == root)
            && let Ok(below) = named.strip_prefix(above)
        {
            root = project;
            prefix = vlie_core::logical_path(below);
        }
    }
    let overrides = config
        .lint
        .overrides
        .iter()
        .map(|entry| PathOverride {
            files: entry.files.clone(),
            levels: Arc::new(LevelTable {
                rules: levels(&entry.rules),
                categories: levels(&entry.categories),
                groups: levels(&entry.groups),
            }),
        })
        .collect();
    PathLints::new(
        vlie_core::logical_path(&root),
        prefix,
        config.lint.exclude.clone(),
        overrides,
    )
}
