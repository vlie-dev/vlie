// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Workspace configuration, warning collection, and baseline resolution.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use vlie_common::Severity;
use vlie_salsa::{DiagnosticsConfig, VlieDatabase};

use crate::CheckError;

/// The `[analysis]` settings a check reads from `.vlie.toml`.
///
/// `None` in any field means the key was absent, which is distinct from a
/// value that happens to match the default: absence defers to a
/// lower-precedence surface, while a present value does not.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct AnalysisSettings {
    /// `[analysis] jobs`.
    pub(crate) jobs: Option<usize>,
    /// `[analysis] memo_scale`.
    pub(crate) memo_scale: Option<usize>,
    /// `[analysis] diet_trees`.
    pub(crate) diet_trees: Option<usize>,
}

/// Record each warning the classpath scan raised — a toolchain JDK whose
/// platform the check replaced with the detected JDK's (REQ-9471), or a
/// dependency archive left off the classpath — and deliver it immediately to
/// `on_warning` so a later configuration failure never drops it (REQ-8661).
pub(crate) fn record_classpath_warnings(
    scanned: &[vlie_workspace::ClasspathWarning],
    warnings: &mut Vec<String>,
    on_warning: &mut dyn FnMut(&str),
) {
    for warning in scanned {
        let message = warning.to_string();
        on_warning(&message);
        warnings.push(message);
    }
}

/// Record that the project model didn't load and the check fell back to
/// convention detection, or that a newer Vlie wrote it (REQ-1127), and
/// deliver it immediately to `on_warning`, which says it in the check's
/// output.
pub(crate) fn record_model_warning(
    report: &vlie_workspace::BootstrapReport,
    warnings: &mut Vec<String>,
    on_warning: &mut dyn FnMut(&str),
) {
    if let Some(warning) = &report.model_warning {
        let message = warning.to_string();
        on_warning(&message);
        warnings.push(message);
    }
}

/// Configuration and extension discovery results from loading a workspace.
pub(crate) struct CheckConfiguration {
    pub(crate) diagnostics: DiagnosticsConfig,
    pub(crate) analysis: AnalysisSettings,
    pub(crate) starlark: vlie_project::StarlarkSection,
    pub(crate) skipped_extensions: Vec<PathBuf>,
}

/// Report extension discovery results consistently for cold and warm checks.
pub(crate) fn record_extension_report(
    report: vlie_workspace::ExtensionReport,
    warnings: &mut Vec<String>,
    on_warning: &mut dyn FnMut(&str),
) -> Vec<PathBuf> {
    let vlie_workspace::ExtensionReport { refused, skipped } = report;
    if !skipped.is_empty() {
        let message = vlie_workspace::skipped_extensions_notice(
            &skipped,
            vlie_project::TrustPolicy::UserList,
        );
        on_warning(&message);
        warnings.push(message);
    }
    for refused in refused {
        let message = refused.to_string();
        on_warning(&message);
        warnings.push(message);
    }
    skipped
}

/// How a workspace load handles `[lint].baseline`.
#[derive(Clone, Default)]
pub(crate) enum BaselineLoad {
    /// Ignore `[lint].baseline` (for non-check commands such as queries and scripts).
    #[default]
    Ignore,
    /// Load `[lint].baseline` relative to `.vlie.toml` when configured.
    Configured,
    /// Use the CLI `--baseline` override and ignore `[lint].baseline`.
    Override(Arc<vlie_workspace::Baseline>),
}

/// Failure loading `.vlie.toml` or its configured baseline.
#[derive(Debug, thiserror::Error)]
pub(crate) enum LoadConfigError {
    #[error(transparent)]
    Config(#[from] vlie_project::ConfigError),
    #[error(transparent)]
    Baseline(#[from] vlie_workspace::BaselineError),
}

impl From<LoadConfigError> for CheckError {
    fn from(error: LoadConfigError) -> Self {
        match error {
            LoadConfigError::Config(error) => Self::Config(error),
            LoadConfigError::Baseline(error) => Self::Baseline(error),
        }
    }
}

/// Resolves `[lint].baseline` relative to `config_path`'s directory and reads
/// it against `project_dir`, honoring any CLI `--baseline` override.
pub(crate) fn load_effective_baseline(
    project_dir: &Path,
    config_path: Option<&Path>,
    config: &vlie_project::Config,
    mode: BaselineLoad,
) -> Result<Option<Arc<vlie_workspace::Baseline>>, vlie_workspace::BaselineError> {
    match mode {
        BaselineLoad::Ignore => Ok(None),
        BaselineLoad::Override(baseline) => Ok(Some(baseline)),
        BaselineLoad::Configured => {
            let Some(config_path) = config_path else {
                return Ok(None);
            };
            let Some(baseline_path) = config.lint.baseline_path(config_path) else {
                return Ok(None);
            };
            vlie_workspace::read_baseline(&baseline_path, project_dir).map(|b| Some(Arc::new(b)))
        }
    }
}

/// Loads `.vlie.toml` — from `config_path` if given (`--config`), otherwise
/// searching upward from `project_dir`; fully permissive if none is found —
/// overrides `db`'s [`vlie_salsa::LanguageVersions`] default from its
/// `[project]` table, and builds the [`DiagnosticsConfig`] `vlie check`
/// resolves every diagnostic's severity against, with `min_severity` as its
/// floor.
///
/// The configuration is stored in `db` too, before any query runs, so each
/// stage can skip a check it turns off (REQ-3915).
///
/// `db` must already be bootstrapped ([`vlie_workspace::bootstrap_workspace`])
/// so the per-module version overrides it recorded survive the default
/// override. Malformed TOML or an invalid `[lint.*]`/`[project.*]` value
/// halts — see `project/specs/SPC-0770-vlie-toml-configuration.md`.
pub(crate) fn load_diagnostics_config(
    db: &mut VlieDatabase,
    project_dir: &Path,
    config_path: Option<&Path>,
    min_severity: Option<Severity>,
    baseline_load: BaselineLoad,
    warnings: &mut Vec<String>,
    on_warning: &mut dyn FnMut(&str),
) -> Result<CheckConfiguration, LoadConfigError> {
    let resolved_config_path = config_path
        .map(Path::to_path_buf)
        .or_else(|| vlie_project::find_config_file(project_dir));
    let config = match &resolved_config_path {
        Some(path) => vlie_project::load(path)?,
        None => vlie_project::Config::default(),
    };
    let baseline = load_effective_baseline(
        project_dir,
        resolved_config_path.as_deref(),
        &config,
        baseline_load,
    )?;
    if config.daemon_ignored {
        let message = vlie_project::config::WORKSPACE_DAEMON_WARNING.to_owned();
        on_warning(&message);
        warnings.push(message);
    }
    for message in config
        .lint
        .unknown_group_warnings()
        .into_iter()
        .chain(config.starlark.unknown_key_warnings())
    {
        on_warning(&message);
        warnings.push(message);
    }
    vlie_workspace::apply_refactor_options(db, &config);
    vlie_workspace::apply_language_versions(db, &config);
    // Apply the shared extension loading rules under per-user trust,
    // recording refusals for the check's output (REQ-1457, REQ-1459).
    let report = vlie_workspace::apply_extensions(
        db,
        &config,
        project_dir,
        vlie_project::is_workspace_trusted(project_dir).into(),
    );
    let skipped_extensions = record_extension_report(report, warnings, on_warning);
    // The `[analysis]` keys ride along rather than getting their own read of the
    // same file: one parse, one set of errors to report.
    let analysis = AnalysisSettings {
        jobs: config.analysis.jobs,
        memo_scale: config.analysis.memo_scale,
        diet_trees: config.analysis.diet_trees,
    };
    let diagnostics =
        vlie_workspace::diagnostics_config(db, &config, project_dir, min_severity, baseline);
    db.set_diagnostics_config(diagnostics);
    Ok(CheckConfiguration {
        diagnostics,
        analysis,
        starlark: config.starlark,
        skipped_extensions,
    })
}
