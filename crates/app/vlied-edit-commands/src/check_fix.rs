// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `vlie check --fix` (`SPC-0750`, `SPC-0370`, `REQ-8881`, `REQ-8882`,
//! `REQ-8883`): apply safe quickfix code actions to a fixpoint over in-memory overlays,
//! preview as a unified diff under `--dry-run`, or write atomically through
//! `vlie-workspace-writes`.

use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use vlie::cli::OutputFormat;
use vlie_core::FileId;
use vlie_diagnostics::Severity;
use vlie_ide_code_actions::code_actions::AnalyzedDiagnostics;
use vlie_ide_diagnostic_reports::reported_severity;
use vlie_workspace_writes::write::WriteError;
use vlied_check::{CheckError, CheckOutcome, LoadConfigError, installed_diagnostics_config};

/// Options controlling `vlie check --fix`.
#[derive(Copy, Clone, Debug)]
pub struct CheckFixOptions<'a> {
    /// Preview edits as a unified diff without writing files; exit 1 when any
    /// fix would apply.
    pub dry_run: bool,
    /// Workspace-relative include globs (empty means all target files).
    pub include: &'a [String],
    /// Workspace-relative exclude globs.
    pub exclude: &'a [String],
    /// Allow writing to files with uncommitted changes or outside version control.
    pub allow_dirty: bool,
}

/// Outcome of a check-fix command.
pub struct CheckFixOutcome {
    /// Remaining diagnostics and check metadata after the fixpoint loop.
    pub check: CheckOutcome,
    /// Total number of diagnostics resolved across all fixpoint passes.
    pub fixed_count: usize,
    /// Number of files modified (or that would be modified under `--dry-run`).
    pub files_changed: usize,
    /// Unified diff of proposed edits when `dry_run` is true (empty otherwise).
    pub diff: String,
}

/// Rendered stdout payload, omitted-diagnostic notice, and exit status for
/// `vlie check --fix`.
pub struct RenderedFixOutput {
    /// Text to write to stdout or `--output`.
    pub payload: String,
    /// Optional stderr notice when `--limit` cut remaining diagnostics.
    pub omitted: Option<crate::output::limit::Omitted>,
    /// Whether the command should exit `1`.
    pub failed: bool,
}

/// Format the stderr summary line for `vlie check --fix` (`REQ-8883`).
#[must_use]
pub fn summary_line(dry_run: bool, fixed_count: usize, remaining_count: usize) -> String {
    if dry_run {
        format!("Would fix {fixed_count} diagnostic(s), {remaining_count} remaining.")
    } else {
        format!("Fixed {fixed_count} diagnostic(s), {remaining_count} remaining.")
    }
}

/// Render stdout payload and compute exit status for `vlie check --fix`.
#[expect(
    clippy::too_many_arguments,
    reason = "shares the exact formatting parameters of render_check"
)]
pub fn render_fix_output(
    outcome: &mut CheckOutcome,
    fixed_count: usize,
    diff: String,
    dry_run: bool,
    threshold: Severity,
    limit: Option<std::num::NonZeroUsize>,
    format: OutputFormat,
    color: bool,
    project_dir: Option<&std::path::Path>,
) -> RenderedFixOutput {
    let remaining_fails = outcome.diagnostics.iter().any(|d| d.severity <= threshold);
    if dry_run {
        return RenderedFixOutput {
            payload: diff,
            omitted: None,
            failed: remaining_fails || fixed_count > 0,
        };
    }
    if outcome.diagnostics.is_empty()
        && outcome.skipped_extensions.is_empty()
        && outcome.text_sources.is_empty()
    {
        return RenderedFixOutput {
            payload: String::new(),
            omitted: None,
            failed: false,
        };
    }
    let omitted = crate::output::limit::cut(&mut outcome.diagnostics, limit);
    let payload = crate::output::render_check_in_project(
        format,
        &outcome.diagnostics,
        color,
        vlie::version(),
        &outcome.skipped_extensions,
        &outcome.text_sources,
        project_dir,
    );
    RenderedFixOutput {
        payload,
        omitted,
        failed: remaining_fails,
    }
}

/// Errors returned by `WorkspaceSession::check_fix`.
#[derive(Debug, thiserror::Error)]
pub enum CheckFixError {
    /// Underlying check or configuration failure.
    #[error(transparent)]
    Check(#[from] CheckError),
    /// Invalid `--include` or `--exclude` glob pattern.
    #[error("invalid glob pattern '{pattern}': {source}")]
    InvalidGlob {
        /// The offending glob string.
        pattern: String,
        /// Underlying globset parse error.
        #[source]
        source: globset::Error,
    },
    /// Shared atomic writer refused or failed to write changed files.
    #[error(transparent)]
    Write(#[from] WriteError),
}

impl From<vlie_sync_dispatch::ConfigError> for CheckFixError {
    fn from(err: vlie_sync_dispatch::ConfigError) -> Self {
        Self::Check(CheckError::Config(err))
    }
}

impl From<vlie_analysis::DriverError> for CheckFixError {
    fn from(err: vlie_analysis::DriverError) -> Self {
        Self::Check(err.into())
    }
}

impl From<LoadConfigError> for CheckFixError {
    fn from(err: LoadConfigError) -> Self {
        Self::Check(err.into())
    }
}

/// Compile the command's include or exclude path globs.
pub fn compile_globs(patterns: &[String]) -> Result<GlobSet, CheckFixError> {
    let mut builder = GlobSetBuilder::new();
    for pattern in patterns {
        let glob = GlobBuilder::new(pattern)
            .literal_separator(true)
            .build()
            .map_err(|source| CheckFixError::InvalidGlob {
                pattern: pattern.clone(),
                source,
            })?;
        builder.add(glob);
    }
    builder
        .build()
        .map_err(|source| CheckFixError::InvalidGlob {
            pattern: patterns.join(", "),
            source,
        })
}

/// The diagnostics of one compilation view used for the fixpoint decision.
/// A compilation view and its completeness for fixpoint processing.
pub fn analyzed_fixpoint_view(
    db: &vlie_salsa::VlieDatabase,
    file_id: FileId,
) -> AnalyzedDiagnostics {
    let Some(sf) = db.lookup_file(file_id) else {
        return AnalyzedDiagnostics::default();
    };
    let report = vlie_analysis::compute_file_diagnostics(
        db,
        sf,
        vlie_salsa::AvailabilityLevel::FullSemantic,
    );
    if report.partial || report.capped {
        return AnalyzedDiagnostics {
            partial: true,
            ..AnalyzedDiagnostics::default()
        };
    }
    let origin = vlie_salsa::source_origin(db, file_id);
    let config = installed_diagnostics_config(db).for_file(db, file_id);
    let diagnostics = report
        .diagnostics
        .iter()
        .filter_map(|d| {
            let base = vlie_salsa::diagnostic_level(db, file_id, d.kind);
            let sev = reported_severity(db, Some(&config), d.kind, base, origin)?;
            Some((d.clone(), sev))
        })
        .collect();
    AnalyzedDiagnostics {
        diagnostics,
        partial: false,
    }
}
