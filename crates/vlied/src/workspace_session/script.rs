// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Script calls on the analysis a daemon retains: that of a command session,
//! or that of an attached editor.

use std::convert::Infallible;
use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use vlie_analysis::DriverError;
use vlie_lsp::session::{CommandSnapshot, Isolation, SessionEndpoint, SessionError, TextSource};
use vlie_script::RunOutput;
use vlie_vfs::Vfs;

use super::WorkspaceSession;
use super::editor::snapshot_result;
use crate::script::live::Revision;
use crate::script::{CheckSettings, OpenError, ScriptCall, apply_buffers, limits_of, run_on};
use crate::{CheckError, Sources};

#[cfg(test)]
mod tests;

/// The state an attempt of a run reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunSource {
    /// The session, which was loaded before the call.
    WarmSession,
    /// The session, which the call loaded.
    ColdSession,
    /// The workspace an editor works on.
    Editor,
    /// A copy of that workspace, for a run an edit restarted.
    EditorCopy,
}

impl fmt::Display for RunSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::WarmSession => "a warm session",
            Self::ColdSession => "a cold session",
            Self::Editor => "the editor's workspace",
            Self::EditorCopy => "a copy of the editor's workspace",
        })
    }
}

/// A run on an editor's workspace.
pub struct EditorRun {
    /// What the script gave.
    pub output: RunOutput,
    /// The files whose text in the editor differs from the disk.
    pub unsaved: Vec<PathBuf>,
}

impl WorkspaceSession {
    /// Runs a script on this session once it reflects what is on disk. Each
    /// file of `buffers` has that text in place of what was saved, and the
    /// session then keeps nothing of the call. Each warning goes to
    /// `on_warning`, and the state the script reads goes to `on_start` once
    /// it is ready.
    ///
    /// The run reads one state from start to end. A cancelled run leaves the
    /// session warm, and a cancelled load leaves it empty.
    ///
    /// # Errors
    ///
    /// Returns an error as [`ScriptWorkspace::open`] does.
    ///
    /// # Panics
    ///
    /// Re-raises a panic of the analysis. The session may then hold half a
    /// change, so its owner must replace it.
    ///
    /// [`ScriptWorkspace::open`]: crate::script::ScriptWorkspace::open
    pub fn run_script(
        &mut self,
        root: &Path,
        buffers: &[(PathBuf, Arc<str>)],
        call: ScriptCall<'_>,
        on_warning: &mut dyn FnMut(&str),
        on_start: &mut dyn FnMut(RunSource),
    ) -> Result<RunOutput, OpenError> {
        let warm = self.prepare_until(root, call.cancelled, on_warning)?;
        let loaded = self
            .loaded
            .as_mut()
            .expect("a prepared session holds a workspace");
        if !buffers.is_empty() {
            apply_buffers(loaded, buffers);
        }
        let unsaved_paths: Arc<[PathBuf]> = buffers.iter().map(|(path, _)| path.clone()).collect();
        let settings = CheckSettings {
            project_root: loaded.project_root.clone(),
            config_path: None,
            jobs: loaded.jobs,
            is_base: false,
            editor: self.editor.clone(),
            unsaved_paths,
        };
        let revision = Revision {
            db: loaded.db.clone(),
            vfs: Arc::new(loaded.vfs.clone()),
            config: loaded.config,
        };
        let limits = limits_of(&loaded.starlark);
        on_start(if warm {
            RunSource::WarmSession
        } else {
            RunSource::ColdSession
        });
        let Ok(output) = run_on(&settings, limits, call, &mut || {
            Ok::<_, Infallible>(revision.clone())
        });
        drop(revision);
        // An attached editor's workspace serves the next call, and unsaved
        // text is no state of the disk.
        if self.editor.is_some() || !buffers.is_empty() {
            self.reset_retained();
        } else {
            crate::sweep_wave(&mut loaded.db);
        }
        Ok(output)
    }

    /// [`prepare`](Self::prepare), given up once `cancelled` is set. Returns
    /// whether the session was warm.
    fn prepare_until(
        &mut self,
        root: &Path,
        cancelled: &AtomicBool,
        on_warning: &mut dyn FnMut(&str),
    ) -> Result<bool, OpenError> {
        let warm = vlie_script::cancellable(cancelled, |stop| {
            self.set_cancellation(Some(Arc::clone(stop)));
            // An interrupted session is reset below, and any other unwind
            // goes on to its owner.
            let prepared = catch_unwind(AssertUnwindSafe(|| {
                stop.scoped(|| {
                    vlie_common::cancellation::checkpoint();
                    self.prepare(root, None, None, None, Sources::Project, on_warning)
                        .map(|prepared| prepared.warm)
                })
            }));
            let interrupted = stop.finish();
            self.set_cancellation(None);
            match prepared {
                Err(payload) if !interrupted || !crate::is_interruption(payload.as_ref()) => {
                    resume_unwind(payload)
                }
                Ok(prepared) if !interrupted => prepared.map_err(CheckError::from),
                _ => {
                    // A handle that was cancelled stays so.
                    self.reset_retained();
                    Err(DriverError::Cancelled.into())
                }
            }
        })??;
        Ok(warm)
    }
}

/// Runs a script on the workspace `editor` serves, with its unsaved text or,
/// for [`TextSource::Disk`], without. Each warning goes to `on_warning`, and
/// the state each attempt reads goes to `on_start` once it is taken.
///
/// The first attempt shares the editor's warm analysis, which an edit
/// cancels. The second reads a copy of the state the edit left, so an editor
/// in use delays a run by one attempt at most.
///
/// # Errors
///
/// Returns an error for which [`OpenError::can_fallback`] holds when the
/// editor's workspace doesn't stand for `root` alone, and otherwise as
/// [`ScriptWorkspace::open`] does.
///
/// [`ScriptWorkspace::open`]: crate::script::ScriptWorkspace::open
pub fn run_script_with_editor(
    editor: &Arc<SessionEndpoint>,
    root: &Path,
    source: TextSource,
    call: ScriptCall<'_>,
    on_warning: &mut dyn FnMut(&str),
    on_start: &mut dyn FnMut(RunSource),
) -> Result<EditorRun, OpenError> {
    let config = vlie_project::load_from(root).map_err(CheckError::from)?;
    let (jobs, _) = vlie_analysis::resolve_jobs(None, config.analysis.jobs);
    let settings = CheckSettings {
        project_root: Vfs::canonical_path(root),
        config_path: None,
        jobs,
        is_base: false,
        editor: Some(Arc::clone(editor)),
        unsaved_paths: Arc::from([]),
    };
    let limits = limits_of(&config.starlark);
    let config = Arc::new(config);
    let mut isolation = Isolation::Shared;
    let mut unsaved = Vec::new();
    let output = run_on(&settings, limits, call, &mut || {
        let snapshot = editor_snapshot(
            editor,
            &settings.project_root,
            &config,
            (source, isolation),
            call.cancelled,
        )?;
        let config = snapshot
            .db
            .diagnostics_config()
            .ok_or(CheckError::Editor(SessionError::Unavailable))?;
        let source = match isolation {
            Isolation::Shared => {
                for warning in &snapshot.warnings {
                    on_warning(warning);
                }
                RunSource::Editor
            }
            Isolation::Private => RunSource::EditorCopy,
        };
        isolation = Isolation::Private;
        unsaved = snapshot.unsaved;
        on_start(source);
        Ok::<_, OpenError>(Revision {
            db: snapshot.db,
            vfs: Arc::new(snapshot.vfs),
            config,
        })
    })?;
    Ok(EditorRun { output, unsaved })
}

/// The editor's state once it reflects what is on disk, tried again while the
/// editor changes it.
fn editor_snapshot(
    editor: &SessionEndpoint,
    root: &Path,
    config: &Arc<vlie_project::Config>,
    (source, isolation): (TextSource, Isolation),
    cancelled: &AtomicBool,
) -> Result<CommandSnapshot, OpenError> {
    loop {
        let snapshot = vlie_script::cancellable(cancelled, |stop| {
            snapshot_result(Some(stop), || {
                // Neither turn refreshes or copies a workspace the script
                // can't read.
                let refresh = editor
                    .call(root.to_path_buf(), stop, |state| {
                        state.require_single_folder()?;
                        Ok::<_, SessionError>(state.prepare_command_refresh())
                    })??
                    .read();
                // The turn runs on the editor's thread, so it owns its inputs.
                let (turn_root, config) = (root.to_path_buf(), Arc::clone(config));
                editor.call(root.to_path_buf(), stop, move |state| {
                    state.require_single_folder()?;
                    state.apply_command_refresh(refresh)?;
                    let report = state.validate_command_config(&turn_root, &config)?;
                    let mut snapshot = state.command_snapshot(source, None, isolation)?;
                    crate::record_extension_report(report, &mut snapshot.warnings, &mut |_| {});
                    Ok::<_, SessionError>(snapshot)
                })?
            })
        })?;
        match snapshot {
            Ok(snapshot) => return Ok(snapshot),
            Err(error) if error.can_retry() => {}
            Err(error) => return Err(CheckError::Editor(error).into()),
        }
    }
}
