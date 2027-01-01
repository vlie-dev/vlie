// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Single-pass and retained-session entry points for the check command.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use vlie::cli::OutputFormat;
use vlie_vfs::Vfs;
use vlied_check::{CheckError, CheckOutcome, CheckReporting, CheckRequest, CheckScope, Measure, Surroundings, LoadedCheckContext, check_snapshot, run_loaded_check};
use vlied_check::load::{LoadOptions, Sources, load_ref_overlay, run_cancellable_load};
use crate::{WorkspaceSession, relativize, workspace_session};

/// Bootstraps a Salsa workspace at `project_dir` and runs the full diagnostic
/// catalog (every pipeline stage, via [`vlie_analysis::all_diagnostics`]) over
/// every indexed file.
///
/// `config_path` is an explicit `.vlie.toml` location (`--config`); `None`
/// searches upward from `project_dir`.
///
/// # Errors
///
/// Returns `Err` if `.vlie.toml` is present but malformed or has an invalid
/// `[lint.*]`/`[project.*]` value, source discovery cannot read a file or
/// directory, or analysis is canceled before every file is checked.
pub fn run_check(
    project_dir: &Path,
    config_path: Option<&Path>,
    jobs_flag: Option<usize>,
) -> Result<CheckOutcome, CheckError> {
    run_check_scoped(
        project_dir,
        config_path,
        jobs_flag,
        None,
        None,
        Measure::default(),
        |warning| tracing::warn!("{warning}"),
    )
}

/// [`run_check`], optionally analyzing a single file instead of the project.
///
/// `only` names one source file to analyze. The workspace is still indexed in
/// full — that is what makes the file's dependency cone resolvable, and it is
/// what an editor does on open — but analysis runs for that file alone.
///
/// `min_severity` is the least severe level reported. `Severity` orders
/// most-severe-first, so `Error` keeps only errors and `Hint` keeps
/// everything. It is part of the configuration each stage reads, so a check
/// whose diagnostic falls below it doesn't run (REQ-3915).
///
/// `measure` names the figures to take beyond the diagnostics. Each classpath
/// or extension warning discovered while loading the project is delivered
/// immediately to `on_warning` (so a later configuration error never drops it,
/// REQ-8661) and also returned in [`CheckOutcome::warnings`].
///
/// # Errors
///
/// As [`run_check`]. A `only` path that matches no indexed file analyzes
/// nothing and reports zero diagnostics rather than failing: the file may
/// legitimately be excluded from the workspace, and that is a finding, not an
/// error.
pub fn run_check_scoped(
    project_dir: &Path,
    config_path: Option<&Path>,
    jobs_flag: Option<usize>,
    only: Option<&Path>,
    min_severity: Option<vlie_diagnostics::Severity>,
    measure: Measure,
    on_warning: impl FnMut(&str),
) -> Result<CheckOutcome, CheckError> {
    run_check_for_output(
        project_dir,
        config_path,
        jobs_flag,
        only.map_or(CheckScope::WorkingSet, CheckScope::File),
        min_severity,
        CheckReporting {
            strict: false,
            measure,
            format: OutputFormat::Text,
        },
        on_warning,
    )
}

/// Runs a scoped check, resolving quickfix code actions for `text`, `json`, and `agent`
/// consumers (`SPC-0760`).
///
/// # Errors
/// Returns the same errors as [`run_check_scoped`].
pub fn run_check_for_output(
    project_dir: &Path,
    config_path: Option<&Path>,
    jobs_flag: Option<usize>,
    scope: CheckScope<'_>,
    min_severity: Option<vlie_diagnostics::Severity>,
    reporting: CheckReporting,
    on_warning: impl FnMut(&str),
) -> Result<CheckOutcome, CheckError> {
    WorkspaceSession::default().check(
        CheckRequest {
            project_dir,
            config_path,
            jobs_flag,
            scope,
            min_severity,
            reporting,
        },
        on_warning,
    )
}

impl WorkspaceSession {
    /// Check dependent paths with only the edited files restored to their
    /// earlier contents.
    pub fn check_hook_baseline(
        &self,
        request: CheckRequest<'_>,
        before: &[(PathBuf, Arc<str>)],
    ) -> Option<CheckOutcome> {
        self.check_overlays(request, before, |_| {})
            .inspect_err(|error| {
                tracing::debug!(error = %error, "hook baseline check failed; skipping baseline diff");
            })
            .ok()
    }

    /// Check a Git ref through a read-only overlay without mutating the
    /// working tree, retained session state, editor overlays, or the store's
    /// path-sensitive tables.
    ///
    /// # Errors
    /// Returns a Git refusal/failure, configuration error, or analysis error.
    pub fn check_base(
        &self,
        request: CheckRequest<'_>,
        reference: &str,
        mut on_warning: impl FnMut(&str),
    ) -> Result<CheckOutcome, CheckError> {
        let CheckRequest {
            project_dir,
            config_path,
            jobs_flag,
            scope,
            min_severity,
            reporting,
        } = request;
        let work_before = vlie_analysis::counters::work_counts();
        let checks_before = check_snapshot();
        let working_tree = self.working_tree_snapshot(project_dir);
        let load_options = LoadOptions {
            config_path,
            jobs_flag,
            min_severity,
            baseline_load: self.baseline_load(),
        };
        let (mut loaded, load_timings) = if let Some(call) = &self.cancellation {
            run_cancellable_load(call, || {
                load_ref_overlay(
                    project_dir,
                    load_options.clone(),
                    reference,
                    working_tree.as_ref(),
                    &mut on_warning,
                )
            })?
        } else {
            load_ref_overlay(
                project_dir,
                load_options,
                reference,
                working_tree.as_ref(),
                &mut on_warning,
            )?
        };
        loaded.db.set_call(self.cancellation.clone());
        run_loaded_check(
            &mut loaded,
            LoadedCheckContext {
                actions: vlied_edit_commands::diagnostic_actions::for_format(reporting.format),
                project_dir,
                config_path,
                scope,
                reporting,
                load_timings: &load_timings,
                warm: false,
                cancellation: self.cancellation.as_ref(),
                work_before: &work_before,
                checks_before: &checks_before,
                fallback_sources: Vec::new(),
                selected: None,
            },
        )
    }

    /// Check a workspace using the analysis already held by this session.
    ///
    /// # Errors
    /// Returns a source discovery, configuration or analysis error as
    /// [`run_check_for_output`] does.
    pub fn check(
        &mut self,
        request: CheckRequest<'_>,
        on_warning: impl FnMut(&str),
    ) -> Result<CheckOutcome, CheckError> {
        if !matches!(request.scope, CheckScope::Text(_)) {
            return self.check_scope(request, on_warning);
        }
        // A database that holds the text is used for this check alone: a
        // session of its own leaves this one's warm analysis as it was, also
        // when the check unwinds.
        let mut session = Self::default();
        session.cancellation.clone_from(&self.cancellation);
        session.probe = self.probe.take();
        session
            .baseline_override
            .clone_from(&self.baseline_override);
        session.check_scope(request, on_warning)
    }

    fn check_scope(
        &mut self,
        request: CheckRequest<'_>,
        mut on_warning: impl FnMut(&str),
    ) -> Result<CheckOutcome, CheckError> {
        let mut fallback_sources = Vec::new();
        if let Some(editor) = &self.editor {
            let mut restarts = workspace_session::editor::Restarts::default();
            let result = loop {
                match workspace_session::editor::snapshot_result(
                    self.cancellation.as_ref(),
                    |reads| self.check_editor(request, reads),
                ) {
                    Err(CheckError::Editor(error)) if restarts.allow(&error) => {}
                    result => break result,
                }
            };
            match result {
                Ok(outcome) => {
                    for warning in &outcome.warnings {
                        on_warning(warning);
                    }
                    return Ok(outcome);
                }
                Err(CheckError::Editor(error)) if error.can_fallback() => {
                    let root = Vfs::canonical_path(request.project_dir);
                    fallback_sources = editor
                        .unsaved_paths()
                        .into_iter()
                        .filter(|path| path.starts_with(&root))
                        .map(|path| {
                            (
                                relativize(&path, &root),
                                vlie_lsp::session::TextSource::Disk,
                            )
                        })
                        .collect();
                }
                Err(error) => return Err(error),
            }
        }
        let CheckRequest {
            project_dir,
            config_path,
            jobs_flag,
            scope,
            min_severity,
            reporting,
        } = request;
        let sources_read = match scope {
            CheckScope::Text(text) if text.surroundings == Surroundings::Alone => Sources::Unread,
            _ => Sources::Project,
        };
        let work_before = vlie_analysis::counters::work_counts();
        let checks_before = check_snapshot();
        let cancellation = self.cancellation.clone();
        let probe = self.probe.take();
        let workspace_session::Prepared {
            loaded,
            timings: load_timings,
            warm,
        } = self.prepare_with_baseline(
            project_dir,
            LoadOptions {
                config_path,
                jobs_flag,
                min_severity,
                baseline_load: self.baseline_load(),
            },
            sources_read,
            &mut on_warning,
        )?;
        match probe {
            Some(vlie::cli::SessionProbe::Panic) => panic!("injected workspace check panic"),
            Some(vlie::cli::SessionProbe::Wait) => {
                on_warning("session probe entered");
                loop {
                    vlie_runtime::cancellation::checkpoint();
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
            }
            Some(vlie::cli::SessionProbe::Drain) => {
                on_warning("session probe entered");
                let release = project_dir.join(".vlie-probe-release");
                while !release.is_file() {
                    vlie_runtime::cancellation::checkpoint();
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
            }
            Some(vlie::cli::SessionProbe::Saturate) => {
                workspace_session::saturate_batch(
                    project_dir,
                    loaded.jobs,
                    cancellation.as_ref(),
                    &mut on_warning,
                );
            }
            None => {}
        }
        run_loaded_check(
            loaded,
            LoadedCheckContext {
                actions: vlied_edit_commands::diagnostic_actions::for_format(reporting.format),
                project_dir,
                config_path,
                scope,
                reporting,
                load_timings: &load_timings,
                warm,
                cancellation: cancellation.as_ref(),
                work_before: &work_before,
                checks_before: &checks_before,
                fallback_sources,
                selected: None,
            },
        )
    }
}
